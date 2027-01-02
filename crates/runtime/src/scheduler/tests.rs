use super::*;
use hinomo_media::NvencCodec;

#[tokio::test]
async fn legacy_mkv_checkpoints_resume_without_rerunning_kukkiri_or_lama() {
    use crate::pipeline::{MOSAIC_KUKKIRI_LTX_ENGINE_ID, WATERMARK_LAMA_ENGINE_ID};
    for (engine, stage, encoder, codec) in [
        (
            MOSAIC_KUKKIRI_LTX_ENGINE_ID,
            Stage::MosaicRestoration,
            "ffv1",
            "ffv1",
        ),
        (
            WATERMARK_LAMA_ENGINE_ID,
            Stage::WatermarkRemoval,
            "libx265",
            "hevc",
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let scheduler = make_test_scheduler(root);
        let db = &scheduler.inner.sqlite;
        let mut request = checkpoint_request(root);
        if codec == "ffv1" {
            request.stages.truncate(1);
            request.job.stage_order = hinomo_core::domain::StageOrder::new(vec![stage]).unwrap();
        } else {
            let upscale = &mut request.stages[1];
            upscale.command.program = std::env::var_os("HINOMO_PYTHON")
                .unwrap_or_else(|| "python".into())
                .into();
            upscale.command.args = vec![Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../engines/upscale-tspan/entrypoint.py")
                .into_os_string()];
            upscale
                .params
                .insert("dry_run_upscale".into(), Value::Bool(true));
            upscale.params.insert("scale".into(), Value::from(2));
        }
        let spec = &mut request.stages[0];
        spec.engine_id = engine.into();
        spec.stage = stage;
        spec.stage_id = crate::pipeline::canonical_stage_id(stage).into();
        spec.artifact_name = format!("{engine}.mkv").into();
        spec.params.clear();
        if codec == "hevc" {
            spec.params.insert(
                CHECKPOINT_PARAM.into(),
                serde_json::json!(CheckpointMode::NearLosslessNvenc),
            );
        }
        let id = request.job.id.clone();
        let failed = scheduler.submit(request).wait().await.unwrap();
        assert_eq!(failed.state, JobState::Failed);
        let stored = db.load_resumable_job(&id).unwrap();
        let plan = serde_json::to_string(&stored.stages).unwrap();
        let workspace = db
            .begin_with_plan(&stored.job, &root.join("work/proposed"), &plan)
            .unwrap();
        let path = if codec == "hevc" {
            assert_eq!(stored.stages.len(), 2);
            assert!(!stored.stages[1].params.contains_key(CHECKPOINT_PARAM));
            workspace.join(format!("checkpoint-{}.mkv", Uuid::new_v4()))
        } else {
            workspace.join(format!("{engine}.mkv"))
        };
        let mut cmd = hinomo_core::background_command("ffmpeg");
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:duration=0.5",
            "-c:v",
            encoder,
        ]);
        if codec == "hevc" {
            cmd.args(["-x265-params", "pools=1:frame-threads=1:log-level=error"]);
        }
        assert!(cmd.arg(&path).status().unwrap().success());
        let artifact = ValidatedArtifact::from_existing(&workspace, &path).unwrap();
        db.commit_checkpoint(&id, &stored.stages[0].stage_id, &artifact)
            .unwrap();
        db.finish(&id, JobState::Failed, &[], 0).unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let result = scheduler
            .resume_job(
                &id,
                SubmitOptions {
                    progress: Some(tx),
                    ..Default::default()
                },
            )
            .unwrap()
            .wait()
            .await
            .unwrap();
        assert_eq!(
            result.state,
            JobState::Completed,
            "{engine}: {:?}",
            result.failure
        );
        assert_eq!(result.attempts.len(), usize::from(codec == "hevc"));
        let update = rx.try_recv().unwrap();
        assert_eq!(update.phase, "checkpoint_reused");
        assert_eq!(update.stage_id, stored.stages[0].stage_id);
        let info = MediaTools::default()
            .verify_artifact(&result.outputs[0].path, &ArtifactExpectation::default())
            .unwrap();
        assert_eq!(info.video_codec, "ffv1");
        assert_eq!(info.width, if codec == "hevc" { 320 } else { 160 });
    }
}

#[test]
fn ffmpeg_summary_limits_unicode_and_keeps_the_cause_and_last_line() {
    let message = format!(
        "progress\ncodec error: {}\n\n  mux failed\t\n",
        "가".repeat(400)
    );
    let summary = ffmpeg_error_summary(message.as_bytes());
    assert!(summary.starts_with("codec error"));
    assert!(summary.ends_with("mux failed"));
    assert!(summary.chars().count() <= 200);
    assert!(!summary.contains(char::is_control));
    assert!(ffmpeg_error_summary(b"  \n").is_empty());
}

#[test]
fn private_subtitle_names_do_not_identify_the_source() {
    let source = Path::new("private-original.mp4");
    let stem = subtitle_output_stem(source, true);
    assert!(!stem.contains("private-original"));
    assert_ne!(stem, subtitle_output_stem(source, true));
    assert_eq!(subtitle_output_stem(source, false), "private-original");
}

#[tokio::test]
async fn final_major_02_forced_wait_io_error_blocks_gpu() {
    let gate = Arc::new(GpuGate::default());
    let waited = crate::supervisor::wait_child(
        async { Err(io::Error::other("synthetic child wait I/O failure")) },
        std::time::Duration::from_secs(1),
    )
    .await;
    assert!(
        matches!(
            &waited,
            Err(crate::supervisor::SupervisorError::TreeTermination)
        ),
        "a forced child wait I/O error was not classified as TreeTermination"
    );
    let report = waited.map(|_| unreachable!("injected wait must fail"));
    assert!(matches!(
        gate.accept_attempt(Path::new("test"), report),
        Err(SchedulerError::GpuUnavailable)
    ));
    gate.resume();
    assert!(matches!(
        gate.acquire(false, Turn::PREVIEW, &CancellationToken::new())
            .await,
        Err(SchedulerError::GpuUnavailable)
    ));
}

#[tokio::test]
async fn major_m3_resume_does_not_release_unconfirmed_engine_tree() {
    let gate = Arc::new(GpuGate::default());
    gate.block_tree(Path::new("test"));
    gate.resume();
    assert!(matches!(
        gate.acquire(false, Turn::PREVIEW, &CancellationToken::new())
            .await,
        Err(SchedulerError::GpuUnavailable)
    ));
}

struct ReadyGpuStub;
#[async_trait::async_trait]
impl crate::supervisor::GpuMonitor for ReadyGpuStub {
    async fn available_vram_mb(&self) -> Result<u64, crate::supervisor::RecoveryError> {
        Ok(16384)
    }
}

struct UnusedTransportStub;
#[async_trait::async_trait]
impl crate::translate::TranslationTransport for UnusedTransportStub {
    async fn complete(
        &self,
        _request: crate::translate::TranslationRequest<'_>,
    ) -> Result<crate::translate::TranslationResponse, crate::translate::TranslateError> {
        Err(crate::translate::TranslateError::Transport)
    }
}

fn make_test_scheduler(root: &Path) -> Scheduler {
    let sqlite = Arc::new(SqliteStore::open(&root.join("state.sqlite")).unwrap());
    let supervisor = Supervisor::new(
        Arc::new(ReadyGpuStub),
        crate::supervisor::SupervisorConfig::default(),
    );
    let translation = TranslationService::new(
        Arc::new(UnusedTransportStub),
        std::time::Duration::from_secs(5),
    );
    Scheduler::new(
        supervisor,
        translation,
        sqlite,
        &root.join("work"),
        &root.join("private"),
        Arc::new(NoCompletionHook),
    )
    .unwrap()
}

fn checkpoint_request(root: &Path) -> JobRequest {
    use crate::pipeline::{build_video_pipeline_job, VideoPipelineJobSpec};
    use hinomo_core::domain::{PrivateMode, StageOrder};

    let source = sample_video(root, "source.mp4", "yuv420p");
    let stages = [
        (Stage::WatermarkRemoval, "watermark-lama"),
        (Stage::Upscaling, "upscale-tspan"),
    ];
    build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: "checkpoint".into(),
        source_media: SourceMedia::new(source.path()).unwrap(),
        clip_range: None,
        stage_order: StageOrder::new(stages.iter().map(|(stage, _)| *stage).collect()).unwrap(),
        stages: stages
            .into_iter()
            .map(|(stage, id)| {
                VideoStageSpec::custom(
                    stage,
                    id,
                    EngineCommand {
                        program: "unused".into(),
                        args: vec![],
                        env: Default::default(),
                    },
                    Map::new(),
                )
            })
            .collect(),
        output_directory: root.join("outputs"),
        private_mode: PrivateMode(false),
        hardware_tier: None,
        priority: 0,
    })
    .unwrap()
}

fn sample_video(root: &Path, name: &str, pix_fmt: &str) -> ValidatedArtifact {
    let path = root.join(name);
    assert!(hinomo_core::background_command("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=24:duration=0.5",
            "-c:v",
            "libx264",
            "-pix_fmt",
            pix_fmt
        ])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    ValidatedArtifact::from_existing(root, &path).unwrap()
}

#[test]
fn direct_checkpoint_output_includes_last_stage_and_keeps_kukkiri_mp4() {
    use crate::pipeline::{MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID, MOSAIC_KUKKIRI_LTX_ENGINE_ID};
    let tmp = tempfile::tempdir().unwrap();
    let mut request = checkpoint_request(tmp.path());
    for (mode, ext, codec) in [
        (CheckpointMode::NearLosslessNvenc, "mp4", "h264"),
        (CheckpointMode::LosslessFfv1, "mkv", "ffv1"),
    ] {
        request.set_checkpoint_mode(mode);
        for stage in &request.stages {
            let (path, validation) = checkpoint_output(stage).unwrap();
            assert_eq!(path, PathBuf::from(format!("{}.{ext}", stage.engine_id)));
            assert_eq!(
                validation,
                ArtifactValidation::Media(ArtifactExpectation {
                    video_codec: Some(codec.into()),
                    ..Default::default()
                })
            );
        }
        for id in [
            MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID,
            MOSAIC_KUKKIRI_LTX_ENGINE_ID,
        ] {
            let spec = VideoStageSpec::custom(
                Stage::MosaicRestoration,
                id,
                request.stages[0].command.clone(),
                Map::new(),
            );
            let (path, validation) = video_output(
                id,
                mode,
                PathBuf::from(format!("{id}.mkv")),
                ArtifactValidation::default(),
            );
            assert_eq!(path, PathBuf::from(format!("{id}.mp4")));
            assert_eq!(spec.artifact_name, Some(path));
            assert_eq!(spec.validation, Some(validation.clone()));
            assert_eq!(
                validation,
                ArtifactValidation::Media(ArtifactExpectation {
                    allowed_video_codecs: Some(vec!["h264".into(), "hevc".into(), "av1".into()]),
                    ..Default::default()
                })
            );
        }
    }
}

#[tokio::test]
async fn resume_uses_latest_checkpoint_after_cleanup_and_falls_back_on_corruption() {
    let tmp = tempfile::tempdir().unwrap();
    let scheduler = make_test_scheduler(tmp.path());
    let inner = &scheduler.inner;
    let mut request = checkpoint_request(tmp.path());
    request.set_checkpoint_mode(CheckpointMode::NearLosslessNvenc);
    let workspace = tmp.path().join("work/job");
    fs::create_dir(&workspace).unwrap();
    let db = &inner.sqlite;
    db.begin(&request.job, &workspace).unwrap();
    let first = sample_video(&workspace, "first.mp4", "yuv420p");
    let last = sample_video(&workspace, "last.mp4", "yuv420p");
    inner
        .commit_video_checkpoint(&request, 0, None, &first)
        .unwrap();
    inner
        .commit_video_checkpoint(&request, 1, Some(&first), &last)
        .unwrap();
    assert!(!first.path().exists());
    let rows = db.checkpoints(&request.job.id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].path, last.path());
    assert_eq!(
        db.list_jobs().unwrap()[0].completed_stages,
        request.job.stage_order.stages()
    );

    inner.gpu.block_tree(&workspace);
    for damaged in [false, true] {
        if damaged {
            fs::copy(last.path(), first.path()).unwrap();
            db.commit_checkpoint(&request.job.id, &request.stages[0].stage_id, &first)
                .unwrap();
            fs::write(last.path(), b"corrupt").unwrap();
        }
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut machine = JobStateMachine::new(true, false).unwrap();
        machine.start().unwrap();
        let result = inner
            .run_video(
                &request,
                inner.gpu.job_turn(0),
                false,
                &workspace,
                request.job.source_media.path(),
                &Arc::new(Mutex::new(machine)),
                &CancellationToken::new(),
                &AtomicBool::new(false),
                Some(&tx),
            )
            .await;
        assert!(result.attempts.is_empty());
        if damaged {
            assert!(matches!(
                result.failure,
                Some(SchedulerError::GpuUnavailable)
            ));
            assert_eq!(result.artifact.as_ref(), Some(&first));
        } else {
            assert!(result.failure.is_none());
            assert_eq!(result.artifact.as_ref(), Some(&last));
            assert_eq!(result.engine_id.as_deref(), Some("upscale-tspan"));
            assert!(last.path().is_file());
        }
        for stage in &request.stages[..if damaged { 1 } else { 2 }] {
            let event = rx.try_recv().unwrap();
            assert_eq!(event.phase, "checkpoint_reused");
            assert_eq!(event.stage_id, stage.stage_id);
        }
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn checkpoint_cleanup_preserves_failed_deletes_and_handles_missing_and_private_files() {
    for (private, missing, blocked) in [
        (false, true, false),
        (false, false, true),
        (true, false, false),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let scheduler = make_test_scheduler(tmp.path());
        let inner = &scheduler.inner;
        let mut request = checkpoint_request(tmp.path());
        request.job.private_mode.0 = private;
        let id = &request.job.id;
        let workspace = tmp.path().join("work/job");
        fs::create_dir(&workspace).unwrap();
        if private {
            inner.memory.begin(id).unwrap();
        } else {
            inner.sqlite.begin(&request.job, &workspace).unwrap();
        }
        let artifact = |name: &str| {
            let path = workspace.join(name);
            fs::write(&path, b"video").unwrap();
            ValidatedArtifact::from_existing(&workspace, &path).unwrap()
        };
        let first = artifact("first");
        let last = artifact("last");
        inner
            .commit_video_checkpoint(&request, 0, None, &first)
            .unwrap();
        if missing || blocked {
            fs::remove_file(first.path()).unwrap();
        }
        if blocked {
            fs::create_dir(first.path()).unwrap();
        }
        inner
            .commit_video_checkpoint(&request, 1, Some(&first), &last)
            .unwrap();
        assert_eq!(first.path().exists(), blocked);
        assert!(last.path().is_file());
        let rows = inner.sqlite.checkpoints(id).unwrap();
        assert_eq!(
            rows.len(),
            if private {
                0
            } else if blocked {
                2
            } else {
                1
            }
        );
    }
}

#[tokio::test]
async fn stream_copy_requires_kukkiri_matching_codec_pixel_format_and_mp4() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let kukkiri = crate::pipeline::MOSAIC_KUKKIRI_LTX_ENGINE_ID;
    let video = sample_video(root, "video.mp4", "yuv420p");
    let other = sample_video(root, "other.mp4", "yuv444p");
    let mkv = sample_video(root, "video.mkv", "yuv420p");
    let disguised = root.join("disguised.mp4");
    fs::rename(mkv.path(), &disguised).unwrap();
    let disguised = ValidatedArtifact::from_existing(root, &disguised).unwrap();
    let tools = MediaTools::default();
    assert!(tools.probe(video.path()).unwrap().is_mp4_container());
    let mov = sample_video(root, "quicktime.mov", "yuv420p");
    let renamed = root.join("quicktime.mp4");
    fs::rename(mov.path(), &renamed).unwrap();
    let quicktime = ValidatedArtifact::from_existing(root, &renamed).unwrap();
    let mov_info = tools.probe(quicktime.path()).unwrap();
    assert_eq!(mov_info.major_brand.as_deref().map(str::trim), Some("qt"));
    assert!(!mov_info.is_mp4_container());
    let info = tools.probe(disguised.path()).unwrap();
    assert!(info.format_name.unwrap().contains("matroska"));
    for (input, id, codec, dest, encoder) in [
        (&video, kukkiri, NvencCodec::H264, "out.mp4", "copy"),
        (&video, kukkiri, NvencCodec::Hevc, "out.mp4", "hevc_nvenc"),
        (&video, kukkiri, NvencCodec::Av1, "out.mp4", "av1_nvenc"),
        (
            &video,
            "upscale-tspan",
            NvencCodec::H264,
            "out.mp4",
            "h264_nvenc",
        ),
        (&other, kukkiri, NvencCodec::H264, "out.mp4", "h264_nvenc"),
        (
            &quicktime,
            kukkiri,
            NvencCodec::H264,
            "out.mp4",
            "h264_nvenc",
        ),
        (
            &disguised,
            kukkiri,
            NvencCodec::H264,
            "out.mp4",
            "h264_nvenc",
        ),
        (&video, kukkiri, NvencCodec::H264, "out.mkv", "h264_nvenc"),
    ] {
        let config = FinalEncodeConfig {
            codec,
            media_tools: MediaTools::default(),
        };
        let destination = root.join(dest);
        let command = final_video_command(
            input,
            Some(id),
            video.path(),
            None,
            None,
            None,
            &destination,
            &config,
            true,
        )
        .await
        .unwrap();
        let args: Vec<_> = command
            .args
            .iter()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert!(args.windows(2).any(|pair| pair == ["-c:v", encoder]));
        assert_eq!(args.contains(&"-cq"), encoder != "copy");
        if encoder == "copy" {
            command.output().unwrap();
            assert_eq!(
                config.media_tools.probe(&destination).unwrap().video_codec,
                "h264"
            );
        }
    }
}

fn dummy_preview_request(source: &Path) -> PreviewSampleRequest {
    PreviewSampleRequest {
        source_media: SourceMedia::new(source).unwrap(),
        sample: hinomo_core::domain::PreviewSample::new(
            hinomo_core::domain::ClipRange::new(0, 1000).unwrap(),
        )
        .unwrap(),
        engine_command: EngineCommand {
            env: Default::default(),
            program: "python".into(),
            args: Vec::new(),
        },
        params: crate::pipeline::WatermarkLamaParams {
            mask_regions: vec![[0.1, 0.1, 0.2, 0.2]],
            crop_padding: 16,
            dry_run_inpaint: true,
        },
        private_mode: hinomo_core::domain::PrivateMode(true),
        frame_samples: 1,
    }
}

#[tokio::test]
async fn major_2_preview_sample_rejected_when_gpu_gate_blocked() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.mp4");
    fs::write(&source, b"stub").unwrap();
    let scheduler = make_test_scheduler(root.path());
    scheduler.inner.gpu.block_tree(root.path());

    let err = scheduler
        .run_preview_sample(
            &MediaTools::default(),
            dummy_preview_request(&source),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, PipelineError::GpuUnavailable), "{err:?}");
}

#[tokio::test]
async fn major_2_preview_tree_termination_blocks_scheduler_gpu_gate() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.mp4");
    fs::write(&source, b"stub").unwrap();
    let scheduler = make_test_scheduler(root.path());

    let mut workspace = scheduler.inner.private.create().unwrap();
    let err = scheduler
        .inner
        .accept_preview_attempt(
            &mut workspace,
            Err(crate::supervisor::SupervisorError::TreeTermination),
        )
        .unwrap_err();
    assert!(matches!(err, PipelineError::GpuUnavailable), "{err:?}");

    // TreeUnconfirmed must remain blocked even after resume() and block subsequent jobs & previews.
    scheduler.resume();
    assert!(matches!(
        scheduler
            .inner
            .gpu
            .acquire(false, Turn::PREVIEW, &CancellationToken::new())
            .await,
        Err(SchedulerError::GpuUnavailable)
    ));
    let preview_err = scheduler
        .run_preview_sample(
            &MediaTools::default(),
            dummy_preview_request(&source),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(preview_err, PipelineError::GpuUnavailable),
        "{preview_err:?}"
    );
}

#[tokio::test]
async fn progress_forwarder_continues_after_broadcast_lag() {
    use hinomo_core::ipc::{IpcHeader, ProgressReport, ProtocolVersion};
    use std::num::NonZeroU64;

    let make_progress = |seq: u64, completed: u64| IpcEvent {
        header: IpcHeader {
            protocol_version: ProtocolVersion::V1,
            job_id: "job-lag".into(),
            stage_id: "stage-lag".into(),
            attempt_id: "attempt-1".into(),
            sequence: NonZeroU64::new(seq).unwrap(),
        },
        body: EventBody::Progress {
            report: ProgressReport::new(completed, NonZeroU64::new(10).unwrap(), None).unwrap(),
        },
    };

    let (event_tx, event_rx) = broadcast::channel::<IpcEvent>(2);
    let (forward_tx, mut forward_rx) = mpsc::unbounded_channel();

    // Overflow the capacity-2 broadcast channel before spawning the forwarder so
    // the first recv() returns RecvError::Lagged.
    for i in 1..=5 {
        let _ = event_tx.send(make_progress(i, i));
    }

    let handle =
        spawn_progress_forwarder(event_rx, forward_tx, "job-lag".into(), "stage-lag".into());

    let _ = event_tx.send(make_progress(6, 6));
    drop(event_tx);
    handle.await.unwrap();

    let mut received = Vec::new();
    while let Ok(update) = forward_rx.try_recv() {
        received.push(update.completed);
    }
    assert!(
        received.contains(&6),
        "forwarder stopped early on Lagged; received={received:?}"
    );
}

#[tokio::test]
async fn confirmed_lease_drop_allows_next_gpu_job() {
    let gate = Arc::new(GpuGate::default());
    let cancel = CancellationToken::new();
    let lease = gate.acquire(false, Turn::PREVIEW, &cancel).await.unwrap();
    drop(lease);
    let next = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        gate.acquire(true, Turn::PREVIEW, &cancel),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!next.recovering);
}

#[tokio::test]
async fn an_earlier_job_keeps_its_place_between_stages() {
    let gate = Arc::new(GpuGate::default());
    let cancel = CancellationToken::new();
    let (first, second) = (gate.job_turn(0), gate.job_turn(0));
    let (tx, mut served) = mpsc::unbounded_channel();
    let queue = |name: &'static str, turn: Turn| {
        let (reserved, cancel, tx) = (gate.reserve(turn), cancel.clone(), tx.clone());
        tokio::spawn(async move {
            let lease = reserved.wait(&cancel).await.unwrap();
            tx.send(name).unwrap();
            drop(lease);
        });
    };

    let stage = gate.acquire(false, first, &cancel).await.unwrap();
    queue("later job", second);
    queue("urgent job", gate.job_turn(1));
    queue("preview", Turn::PREVIEW);
    let next_stage = gate.reserve(first);
    drop(stage);

    assert_eq!(served.recv().await, Some("urgent job"));
    assert_eq!(served.recv().await, Some("preview"));
    let blocked = tokio::time::timeout(std::time::Duration::from_millis(100), served.recv()).await;
    assert!(blocked.is_err(), "a later job started between two stages");

    drop(next_stage.wait(&cancel).await.unwrap());
    assert_eq!(served.recv().await, Some("later job"));
}

#[tokio::test]
async fn a_dropped_place_lets_the_next_job_start() {
    let gate = Arc::new(GpuGate::default());
    let cancel = CancellationToken::new();
    let (first, second) = (gate.job_turn(0), gate.job_turn(0));
    let abandoned = gate.reserve(first);
    let waiting = gate.reserve(second);
    let waiting = tokio::spawn(async move { waiting.wait(&cancel).await.is_ok() });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!waiting.is_finished());
    drop(abandoned);
    let started = tokio::time::timeout(std::time::Duration::from_secs(1), waiting).await;
    assert!(started.unwrap().unwrap());
}

#[tokio::test]
async fn encoding_progress_rises_and_leaves_room_for_the_final_check() {
    let output = b"frame=0\nout_time_us=N/A\nprogress=continue\n\
        out_time_us=-21000\nout_time_us=2500000\nout_time_us=2400000\n\
        out_time_us=5000000\nout_time_us=10500000\nprogress=end\n";
    for private_mode in [false, true] {
        let (tx, mut updates) = mpsc::unbounded_channel();
        let report = EncodeProgress::new(Some(tx), "job", NvencCodec::Hevc, private_mode);
        report.clone().follow(&output[..], 10_000).await;
        report.checking(10_000);
        drop(report);
        let mut seen = Vec::new();
        while let Some(update) = updates.recv().await {
            assert_eq!(update.stage_id, "final-encode");
            assert_eq!(update.total, 10_000);
            assert_eq!(update.message.is_none(), private_mode);
            seen.push(update.completed);
        }
        assert_eq!(seen, [2500, 5000, 9900, 9900]);
    }
}

#[tokio::test]
async fn uncertain_lease_blocks_gpu_but_completes_cpu_subtitles() {
    use hinomo_core::domain::{ClipRange, PrivateMode, StageOrder, SubtitleCue, TermDictionary};
    let root = tempfile::tempdir().unwrap();
    let scheduler = make_test_scheduler(root.path());
    let gate = &scheduler.inner.gpu;
    let cancel = CancellationToken::new();
    let lease = gate.acquire(false, Turn::PREVIEW, &cancel).await.unwrap();
    let uncertain = root.path().join("uncertain");
    assert!(matches!(
        gate.accept_attempt(
            &uncertain,
            Err(crate::supervisor::SupervisorError::TreeTermination)
        ),
        Err(SchedulerError::GpuUnavailable)
    ));
    drop(lease);
    gate.block_local_timeout();
    scheduler.resume();
    for local in [true, false] {
        assert!(matches!(
            gate.acquire(local, Turn::PREVIEW, &cancel).await,
            Err(SchedulerError::GpuUnavailable)
        ));
    }
    let input = root.path().join("source.mp4");
    fs::write(&input, b"source").unwrap();
    let job = JobRequest {
        job: Job {
            id: "cpu".into(),
            source_media: SourceMedia::new(&input).unwrap(),
            clip_range: None,
            stage_order: StageOrder::new(vec![]).unwrap(),
            output_directory: root.path().join("output"),
            private_mode: PrivateMode(true),
        },
        stages: vec![],
        translation: Some(TranslationPlan {
            track: SubtitleTrack {
                language: "ja".into(),
                cues: vec![SubtitleCue {
                    range: ClipRange::new(0, 1000).unwrap(),
                    text: "original".into(),
                }],
            },
            target_language: "ko".into(),
            dictionary: TermDictionary::default(),
            chunk_lines: std::num::NonZeroUsize::MIN,
            overlap: 0,
            remote: None,
            local: None,
            local_required_vram_mb: 0,
            approval: None,
            local_only: false,
        }),
        stt: None,
        stt_translation: None,
        subtitle_output: None,
        priority: 0,
    };
    let result = scheduler.submit(job).wait().await.unwrap();
    assert_eq!(result.state, JobState::Completed);
    assert!(result.outputs.iter().any(|output| output.path.is_file()));
    assert!(gate.must_preserve(&uncertain));
}

#[tokio::test]
async fn failed_attempt_cleans_only_owned_files_and_uncertain_preview_is_preserved() {
    let root = tempfile::tempdir().unwrap();
    let scheduler = make_test_scheduler(root.path());
    let source = root.path().join("input.mp4");
    let cache = root.path().join("hf-cache");
    let output = root.path().join("completed.mp4");
    for path in [&source, &cache, &output] {
        fs::write(path, b"keep").unwrap();
    }
    let report = scheduler.inner.supervisor.execute(AttemptRequest {
        command: EngineCommand {
            env: Default::default(),
            program: std::env::var_os("HINOMO_PYTHON").map(PathBuf::from).unwrap_or_else(|| "python".into()),
            args: vec!["-c".into(), "import pathlib,sys; sys.stdin.readline(); pathlib.Path('tmp').write_bytes(b'partial'); sys.exit(1)".into()],
        },
        job_id:"failure".into(),
        stage_id:"stage".into(),
        spec: RunSpec {
            engine_id:"mock".into(),
            attempt: NonZeroU32::MIN,
            source_media: SourceMedia::new(&source).unwrap(),
            output_path: "partial.mp4".into(),
            clip_range: None,
            private_mode: hinomo_core::domain::PrivateMode(false),
            params: Map::new(),
        },
        work_root: root.path().into(),
        required_vram_mb: 1024,
        validation: ArtifactValidation::NonEmptyFile,
    },CancellationToken::new()).await.unwrap();
    assert!(matches!(
        report.disposition,
        AttemptDisposition::Failed { .. }
    ));
    assert!(report.tree_terminated);
    assert!(!root.path().join(report.attempt_id).exists());
    let mut private = scheduler.inner.private.create().unwrap();
    let partial = private.path().join("partial");
    fs::write(&partial, b"live").unwrap();
    assert!(matches!(
        scheduler.inner.accept_preview_attempt(
            &mut private,
            Err(crate::supervisor::SupervisorError::TreeTermination)
        ),
        Err(PipelineError::GpuUnavailable)
    ));
    drop(private);
    assert_eq!(fs::read(partial).unwrap(), b"live");
    for path in [&source, &cache, &output] {
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }
}

#[tokio::test]
async fn restored_gpu_wait_cancellation_discards_private_video_and_preserves_source() {
    use std::time::Duration;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let scheduler = make_test_scheduler(root);
    let source = root.join("original.mp4");
    assert!(hinomo_core::background_command("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:duration=1",
            "-c:v",
            "libx264"
        ])
        .arg(&source)
        .status()
        .unwrap()
        .success());
    let original = fs::read(&source).unwrap();
    let manager = &scheduler.inner.private;
    let mut workspace = manager.create().unwrap();
    let restored = workspace
        .path()
        .join("attempt/.kukkiri-ltx-job/restored.mp4");
    fs::create_dir_all(restored.parent().unwrap()).unwrap();
    fs::copy(&source, &restored).unwrap();
    let media_tools = MediaTools::default();
    RecoveryMeta::capture(&media_tools, &source, None, OutputContract::default())
        .unwrap()
        .save(workspace.path())
        .unwrap();
    workspace.retain_recoverable().unwrap();
    let sessions = manager.recoverable_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    let session = manager
        .recovery_session(&sessions[0].session_id)
        .unwrap()
        .unwrap();
    let gpu = &scheduler.inner.gpu;
    let held = gpu
        .acquire(false, Turn::PREVIEW, &CancellationToken::new())
        .await
        .unwrap();
    let queued = gpu.notify.notified();
    let job = scheduler
        .submit_restored(
            "restored".into(),
            &root.join("output"),
            session,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools,
                }),
                progress: None,
            },
        )
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), queued)
        .await
        .unwrap();
    assert!(!job.is_finished());
    assert!(restored.is_file());
    job.cancel();
    let result = tokio::time::timeout(Duration::from_secs(5), job.wait())
        .await
        .unwrap()
        .unwrap();
    drop(held);
    assert_eq!(result.state, JobState::Cancelled);
    assert!(result.failure.is_none() && result.outputs.is_empty());
    assert!(!restored.exists());
    assert!(manager.recoverable_sessions().unwrap().is_empty());
    assert_eq!(fs::read(source).unwrap(), original);
}

#[tokio::test]
async fn encoder_checks_vram_only_on_resume_and_confirms_recovery() {
    use crate::supervisor::{GpuMonitor, RecoveryError, SupervisorConfig};
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct Monitor(AtomicUsize);
    #[async_trait::async_trait]
    impl GpuMonitor for Monitor {
        async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
            match self.0.fetch_add(1, Ordering::SeqCst) {
                0 => Err(RecoveryError::QueryFailed),
                _ => Ok(1),
            }
        }
    }

    let monitor = Arc::new(Monitor::default());
    let supervisor = Supervisor::new(monitor.clone(), SupervisorConfig::default());
    let gate = Arc::new(GpuGate::default());
    let cancel = CancellationToken::new();
    let acquire = || gate.acquire_encoder(&supervisor, gate.reserve(Turn::PREVIEW), &cancel);
    drop(acquire().await.unwrap());
    assert_eq!(monitor.0.load(Ordering::SeqCst), 0);
    gate.block_local_timeout();
    gate.resume();
    assert!(matches!(
        acquire().await,
        Err(SchedulerError::GpuUnavailable)
    ));
    assert!(matches!(
        acquire().await,
        Err(SchedulerError::GpuUnavailable)
    ));
    assert_eq!(monitor.0.load(Ordering::SeqCst), 1);
    gate.resume();
    assert!(!acquire().await.unwrap().recovering);
    drop(acquire().await.unwrap());
    assert_eq!(monitor.0.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn engine_end_is_reported_before_the_output_is_checked() {
    use hinomo_core::domain::PrivateMode;
    let tmp = tempfile::tempdir().unwrap();
    let scheduler = make_test_scheduler(tmp.path());
    let source = sample_video(tmp.path(), "source.mp4", "yuv420p");
    let work = tmp.path().join("attempts");
    fs::create_dir(&work).unwrap();
    let attempt = |engine: &str| AttemptRequest {
        command: EngineCommand {
            env: Default::default(),
            program: std::env::var_os("HINOMO_PYTHON")
                .unwrap_or_else(|| "python".into())
                .into(),
            args: vec![Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../engines")
                .join(engine)
                .into_os_string()],
        },
        job_id: "job".into(),
        stage_id: "stage".into(),
        spec: RunSpec {
            engine_id: "mock".into(),
            attempt: NonZeroU32::MIN,
            source_media: SourceMedia::new(source.path()).unwrap(),
            output_path: "result.mkv".into(),
            clip_range: None,
            private_mode: PrivateMode(false),
            params: serde_json::from_str(r#"{"dry_run_upscale":true,"scale":2}"#).unwrap(),
        },
        work_root: work.clone(),
        required_vram_mb: 1024,
        validation: ArtifactValidation::Media(ArtifactExpectation::default()),
    };
    let result = || {
        let attempt = fs::read_dir(&work).unwrap().next().unwrap().unwrap();
        attempt.path().join("result.mkv")
    };
    // Damaging the output in the callback only matters if the check comes later.
    for (engine, damage, called, completed) in [
        ("upscale-tspan/entrypoint.py", false, true, true),
        ("upscale-tspan/entrypoint.py", true, true, false),
        ("no-such-engine.py", false, false, false),
    ] {
        let mut memory_confirmed = None;
        let report = scheduler
            .inner
            .supervisor
            .execute_attempt(
                attempt(engine),
                CancellationToken::new(),
                None,
                Some(Box::new(|confirmed| {
                    memory_confirmed = Some(confirmed);
                    if damage {
                        fs::write(result(), b"damaged").unwrap();
                    }
                })),
            )
            .await
            .unwrap();
        assert_eq!(
            matches!(report.disposition, AttemptDisposition::Completed(_)),
            completed,
            "{engine} {damage}"
        );
        assert_eq!(memory_confirmed, called.then_some(true));
        fs::remove_dir_all(&work).unwrap();
        fs::create_dir(&work).unwrap();
    }
}

#[tokio::test]
async fn only_two_long_checks_run_at_once() {
    let cancel = CancellationToken::new();
    let first = check_slot(&cancel).await.unwrap();
    let _second = check_slot(&cancel).await.unwrap();
    let wait = std::time::Duration::from_millis(50);
    assert!(tokio::time::timeout(wait, check_slot(&cancel))
        .await
        .is_err());
    drop(first);
    drop(check_slot(&cancel).await.unwrap());
    cancel.cancel();
    assert!(check_slot(&cancel).await.is_err());
}
