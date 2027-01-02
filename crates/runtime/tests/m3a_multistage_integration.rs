use async_trait::async_trait;
use hinomo_core::{
    domain::{
        CheckpointMode, ClipRange, HardwareTier, PrivateMode, SourceMedia, Stage, StageOrder,
    },
    job::JobState,
};
use hinomo_media::{ArtifactExpectation, MediaTools, NvencCodec};
use hinomo_runtime::{
    persistence::SqliteStore,
    pipeline::{
        build_video_pipeline_job, MosaicKukkiriLtxParams, MosaicKukkiriParams, UpscaleSize,
        UpscaleTspanParams, VideoPipelineJobSpec, VideoStageSpec, WatermarkLamaParams,
        UPSCALE_TSPAN_ENGINE_ID,
    },
    scheduler::{
        FinalEncodeConfig, JobProgressUpdate, JobRequest, NoCompletionHook, Scheduler,
        SchedulerError, SubmitOptions,
    },
    supervisor::{
        detect_hardware_tier, detect_hardware_tier_or_default, AttemptDisposition, EngineCommand,
        GpuMonitor, RecoveryError, Supervisor, SupervisorConfig,
    },
    translate::{
        TranslationRequest, TranslationResponse, TranslationService, TranslationTransport,
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};
use tokio::sync::mpsc;

struct FixedGpu {
    total_mb: u64,
    free_mb: u64,
}
#[async_trait]
impl GpuMonitor for FixedGpu {
    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        Ok(self.free_mb)
    }
    async fn total_vram_mb(&self) -> Result<u64, RecoveryError> {
        Ok(self.total_mb)
    }
}

struct FailingGpu;
#[async_trait]
impl GpuMonitor for FailingGpu {
    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        Err(RecoveryError::QueryFailed)
    }
}

struct UnusedTransport;
#[async_trait]
impl TranslationTransport for UnusedTransport {
    async fn complete(
        &self,
        _request: TranslationRequest<'_>,
    ) -> Result<TranslationResponse, hinomo_runtime::translate::TranslateError> {
        Err(hinomo_runtime::translate::TranslateError::Transport)
    }
}

mod video_dependencies;
use video_dependencies::python;

fn repository_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
        .canonicalize()
        .unwrap()
}

fn engine_cmd(relative: &str) -> EngineCommand {
    EngineCommand {
        env: Default::default(),
        program: python(),
        args: vec![repository_path(relative).into_os_string()],
    }
}

fn dependencies_available() -> bool {
    video_dependencies::available(true)
}

/// Generates a 320x240 @ 24fps 3s MP4 with a bright white watermark rectangle at ROI [0.6, 0.7, 0.25, 0.15]
/// and a 660Hz AAC audio track.
fn make_watermarked_av_source(dir: &Path) -> PathBuf {
    let source = dir.join("source_watermarked_audio.mp4");
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=660:sample_rate=48000",
            "-vf",
            "drawbox=x=192:y=168:w=80:h=36:color=white:t=fill",
            "-t",
            "3",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    source
}

fn make_scheduler(root: &Path) -> (Scheduler, Arc<SqliteStore>, PathBuf, PathBuf) {
    make_scheduler_with_tools(root, MediaTools::default())
}

fn make_scheduler_with_tools(
    root: &Path,
    tools: MediaTools,
) -> (Scheduler, Arc<SqliteStore>, PathBuf, PathBuf) {
    let work_root = root.join("work");
    let private_root = root.join("private");
    let sqlite = Arc::new(SqliteStore::open(&root.join("state.sqlite")).unwrap());
    let supervisor = Supervisor::new(
        Arc::new(FixedGpu {
            total_mb: 16303,
            free_mb: 14000,
        }),
        SupervisorConfig {
            cancel_grace: Duration::from_secs(5),
            io_timeout: Duration::from_secs(10),
            recovery_timeout: Duration::from_millis(200),
            recovery_interval: Duration::from_millis(20),
            attempt_timeout: Some(Duration::from_secs(120)),
            stderr_capacity: 16 * 1024,
        },
    )
    .with_media_tools(tools);
    let translation = TranslationService::new(Arc::new(UnusedTransport), Duration::from_secs(30));
    let scheduler = Scheduler::new(
        supervisor,
        translation,
        sqlite.clone(),
        &work_root,
        &private_root,
        Arc::new(NoCompletionHook),
    )
    .unwrap();
    (scheduler, sqlite, work_root, private_root)
}

fn assert_workspace_clean(root: &Path) {
    for entry in fs::read_dir(root).unwrap() {
        assert_eq!(entry.unwrap().file_name(), ".scheduler-lock");
    }
}

fn assert_roi_watermark_changed(output_video: &Path) {
    let script = r#"
import av, numpy, sys
with av.open(sys.argv[1]) as container:
    stream = container.streams.video[0]
    frame = next(container.decode(stream)).to_ndarray(format="rgb24")
h, w = frame.shape[:2]
y0, y1 = int(h * 0.72), int(h * 0.83)
x0, x1 = int(w * 0.62), int(w * 0.83)
roi_mean = float(frame[y0:y1, x0:x1].mean())
# Original drawbox was solid white (255.0). After LaMa dry-run inpainting, mean must drop well below 245.
assert roi_mean < 245.0, f"expected watermark ROI to be inpainted (mean={roi_mean:.2f})"
"#;
    let check = Command::new(python())
        .args(["-c", script, output_video.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "ROI watermark check failed: {}",
        String::from_utf8_lossy(&check.stderr)
    );
}

fn three_stage_request(root: &Path) -> JobRequest {
    let source_path = make_watermarked_av_source(root);
    let clip = ClipRange::new(500, 2000).unwrap();
    build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: "job-m3a-default-3stage".into(),
        source_media: SourceMedia::new(&source_path).unwrap(),
        clip_range: Some(clip),
        stage_order: StageOrder::default(),
        stages: vec![
            VideoStageSpec::watermark_lama(
                engine_cmd("engines/watermark-lama/entrypoint.py"),
                WatermarkLamaParams {
                    mask_regions: vec![[0.6, 0.7, 0.25, 0.15]],
                    crop_padding: 16,
                    dry_run_inpaint: true,
                },
            )
            .unwrap(),
            VideoStageSpec::mosaic_kukkiri_kiyo_v4(
                engine_cmd("engines/mosaic-kukkiri-kiyo-v4/entrypoint.py"),
                MosaicKukkiriParams {
                    dry_run_restore: true,
                    ..Default::default()
                },
            )
            .unwrap(),
            VideoStageSpec::upscale_tspan(
                engine_cmd("engines/upscale-tspan/entrypoint.py"),
                UpscaleTspanParams {
                    scale: 2.0,
                    dry_run_upscale: true,
                    ..UpscaleTspanParams::for_tier(HardwareTier::Gb16)
                },
            )
            .unwrap(),
        ],
        output_directory: root.join("outputs"),
        private_mode: PrivateMode(false),
        hardware_tier: Some(HardwareTier::Gb16),
        priority: 0,
    })
    .unwrap()
}

#[tokio::test]
async fn custom_upscale_checkpoint_survives_resume_and_hevc_nvenc() {
    if !dependencies_available() {
        return;
    }
    for (mode, extension, codec) in [
        (CheckpointMode::NearLosslessNvenc, "mp4", "h264"),
        (CheckpointMode::LosslessFfv1, "mkv", "ffv1"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, sqlite, work_root, _) = make_scheduler(root.path());
        let source = make_watermarked_av_source(root.path());
        let tools = MediaTools::default();
        let clip = ClipRange::new(500, 2000).unwrap();
        let bounds = tools
            .probe(&source)
            .unwrap()
            .expected_duration_bounds(Some(clip))
            .unwrap();
        assert_eq!(bounds, (1000, 2000));
        let size = UpscaleSize {
            width: 482,
            height: 362,
        };
        let mut request = build_video_pipeline_job(VideoPipelineJobSpec {
            job_id: "custom".into(),
            source_media: SourceMedia::new(&source).unwrap(),
            clip_range: Some(clip),
            stage_order: StageOrder::new(vec![Stage::Upscaling]).unwrap(),
            stages: vec![VideoStageSpec::upscale_tspan(
                engine_cmd("engines/upscale-tspan/entrypoint.py"),
                UpscaleTspanParams {
                    output_size: Some(size),
                    dry_run_upscale: true,
                    ..UpscaleTspanParams::for_tier(HardwareTier::Gb16)
                },
            )
            .unwrap()],
            output_directory: root.path().join("outputs"),
            private_mode: PrivateMode(false),
            hardware_tier: Some(HardwareTier::Gb16),
            priority: 0,
        })
        .unwrap();
        request.set_checkpoint_mode(mode);
        let options = |media_tools| SubmitOptions {
            final_encode: Some(FinalEncodeConfig {
                codec: NvencCodec::Hevc,
                media_tools,
            }),
            progress: None,
        };
        let interrupted = scheduler
            .submit_with_options(
                request,
                options(MediaTools::new(
                    root.path().join("missing-encoder"),
                    "ffprobe",
                )),
            )
            .wait()
            .await
            .unwrap();
        assert_eq!(interrupted.state, JobState::Failed);
        let saved = sqlite.checkpoints("custom").unwrap();
        assert_eq!(saved.len(), 1, "{:?}", interrupted.attempts);
        let checkpoint = &saved[0].path;
        assert!(checkpoint.ends_with(format!("upscale-tspan.{extension}")));
        let expected = ArtifactExpectation {
            dimensions: Some((size.width, size.height)),
            duration_ms: Some(bounds),
            video_codec: Some(codec.into()),
            ..Default::default()
        };
        let info = tools.verify_artifact(checkpoint, &expected).unwrap();
        if mode == CheckpointMode::NearLosslessNvenc {
            assert!(info.is_mp4_container());
            assert_eq!(info.pix_fmt.as_deref(), Some("yuv420p"));
        }

        let result = scheduler
            .resume_job("custom", options(MediaTools::default()))
            .unwrap()
            .wait()
            .await
            .unwrap();
        assert_eq!(result.state, JobState::Completed, "{:?}", result.failure);
        assert!(result.attempts.is_empty());
        tools
            .verify_artifact(
                &result.outputs[0].path,
                &ArtifactExpectation {
                    video_codec: Some("hevc".into()),
                    audio_codecs: Some(vec!["aac".into()]),
                    ..expected
                },
            )
            .unwrap();
        assert!(sqlite.checkpoints("custom").unwrap().is_empty());
        assert_workspace_clean(&work_root);
    }
}

#[tokio::test]
async fn direct_mp4_resumes_at_upscaling_after_watermark_checkpoint_was_pruned() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (scheduler, sqlite, work_root, _) = make_scheduler(root.path());
    let mut request = three_stage_request(root.path());
    request.set_checkpoint_mode(CheckpointMode::NearLosslessNvenc);
    let id = request.job.id.clone();
    let marker = root.path().join("interrupted");
    request.stages[2].command.args.splice(
        0..0,
        [
            "-c".into(),
            r#"import pathlib, runpy, sys
marker = pathlib.Path(sys.argv[1])
if not marker.exists():
    marker.touch()
    sys.exit(1)
runpy.run_path(sys.argv[2], run_name="__main__")"#
                .into(),
            marker.clone().into_os_string(),
        ],
    );
    let failed = scheduler.submit(request).wait().await.unwrap();
    assert_eq!(failed.state, JobState::Failed);
    assert_eq!(failed.attempts.len(), 3);
    assert!(marker.is_file());
    let AttemptDisposition::Completed(first) = &failed.attempts[0].disposition else {
        panic!("missing watermark artifact");
    };
    assert!(first.path().ends_with("watermark-lama.mp4"));
    assert!(!first.path().exists());
    let saved = sqlite.checkpoints(&id).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].stage_id, "mosaic-restoration");
    assert!(saved[0].path.ends_with("mosaic-kukkiri-kiyo-v4.mp4"));
    let tools = MediaTools::default();
    assert_eq!(tools.probe(&saved[0].path).unwrap().video_codec, "h264");
    assert_eq!(
        sqlite.list_jobs().unwrap()[0].completed_stages,
        [Stage::WatermarkRemoval, Stage::MosaicRestoration]
    );
    drop(scheduler);
    let (scheduler, _, _, _) = make_scheduler(root.path());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let resumed = scheduler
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
    assert_eq!(resumed.state, JobState::Completed, "{:?}", resumed.failure);
    assert_eq!(resumed.attempts.len(), 1);
    let AttemptDisposition::Completed(last) = &resumed.attempts[0].disposition else {
        panic!("missing upscale artifact");
    };
    assert!(last.path().ends_with("upscale-tspan.mp4"));
    let reused: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|event| event.phase == "checkpoint_reused")
        .map(|event| event.stage_id)
        .collect();
    assert_eq!(reused, ["watermark-removal", "mosaic-restoration"]);
    let info = tools.probe(&resumed.outputs[0].path).unwrap();
    assert_eq!(info.video_codec, "h264");
    assert_eq!(info.pix_fmt.as_deref(), Some("yuv420p"));
    assert_eq!((info.width, info.height), (640, 480));
    assert!(sqlite.checkpoints(&id).unwrap().is_empty());
    assert_workspace_clean(&work_root);
}

#[tokio::test]
async fn default_three_stage_pipeline_with_clip_range_audio_and_cleanup() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (scheduler, sqlite, work_root, _) = make_scheduler(root.path());
    let request = three_stage_request(root.path());

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
    let result = scheduler
        .submit_with_options(
            request,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools: MediaTools::default(),
                }),
                progress: Some(progress_tx),
            },
        )
        .wait()
        .await
        .unwrap();

    assert_eq!(result.state, JobState::Completed);
    assert_eq!(result.attempts.len(), 3);
    assert_eq!(result.outputs.len(), 1);

    let mut stage_sequence = Vec::new();
    while let Ok(update) = progress_rx.try_recv() {
        if update.phase == "stage" && stage_sequence.last() != Some(&update.stage_id) {
            stage_sequence.push(update.stage_id);
        }
    }
    assert_eq!(
        stage_sequence,
        vec!["watermark-removal", "mosaic-restoration", "upscaling"]
    );

    // Verify no ClipRange double-trimming (1500ms), 2x resolution (640x480), HEVC + AAC passthrough.
    let tools = MediaTools::default();
    let info = tools
        .verify_artifact(
            &result.outputs[0].path,
            &ArtifactExpectation {
                dimensions: Some((640, 480)),
                video_codec: Some("hevc".into()),
                allowed_video_codecs: None,
                audio_codecs: Some(vec!["aac".into()]),
                duration_ms: Some((1500, 300)),
            },
        )
        .unwrap();
    assert_eq!((info.width, info.height), (640, 480));
    assert_roi_watermark_changed(&result.outputs[0].path);

    // Checkpoints and work directory must be cleaned up after completion.
    assert!(sqlite
        .checkpoints("job-m3a-default-3stage")
        .unwrap()
        .is_empty());
    assert_workspace_clean(&work_root);
    let listed = sqlite.list_jobs().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, "completed");
    assert_eq!(
        listed[0].stage_order,
        vec![
            Stage::WatermarkRemoval,
            Stage::MosaicRestoration,
            Stage::Upscaling
        ]
    );
    assert_eq!(listed[0].completed_stages, listed[0].stage_order);
    assert!(!listed[0].resumable);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_jobs_finish_in_submission_order() {
    if !dependencies_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (scheduler, ..) = make_scheduler(tmp.path());
    let (tx, mut updates) = mpsc::unbounded_channel();
    let mut jobs = Vec::new();
    for id in ["first", "second", "third"] {
        let root = tmp.path().join(id);
        fs::create_dir(&root).unwrap();
        let mut request = three_stage_request(&root);
        request.job.id = id.into();
        jobs.push(scheduler.submit_with_options(
            request,
            SubmitOptions {
                final_encode: None,
                progress: Some(tx.clone()),
            },
        ));
    }
    drop(tx);
    for job in jobs {
        let result = job.wait().await.unwrap();
        assert_eq!(result.state, JobState::Completed, "{:?}", result.failure);
    }
    let order = executed_jobs(&mut updates).await;
    assert_eq!(order.len(), 9, "{order:?}");
    assert_eq!(finishing_order(&order), ["first", "second", "third"]);
    // A later job may only fill the gaps in which an earlier job is being checked.
    let nth = |id, n| {
        let mut stages = order.iter().enumerate().filter(|(_, job)| *job == id);
        stages.nth(n).unwrap().0
    };
    assert!(nth("first", 2) < nth("third", 1), "{order:?}");
}

/// Returns the jobs in the order in which their last stages ran.
fn finishing_order(executed: &[String]) -> Vec<&str> {
    let mut jobs: Vec<&str> = Vec::new();
    for job in executed.iter().rev() {
        if !jobs.contains(&job.as_str()) {
            jobs.insert(0, job);
        }
    }
    jobs
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_job_uses_the_gpu_while_a_finished_stage_is_checked() {
    use std::os::unix::fs::PermissionsExt;
    if !dependencies_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let started = tmp.path().join("second-started");
    // This FFmpeg cannot check a stage until the engine of the second job runs.
    let ffmpeg = tmp.path().join("ffmpeg");
    fs::write(
        &ffmpeg,
        format!(
            "#!/bin/sh\ncase \"$*\" in *.mkv*null*)\n  n=0\n  while [ ! -e {started:?} ]; do\n    \
             n=$((n+1)); [ $n -gt 200 ] && exit 1; sleep 0.1\n  done;;\nesac\n\
             exec ffmpeg \"$@\"\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&ffmpeg, fs::Permissions::from_mode(0o755)).unwrap();
    let (scheduler, ..) = make_scheduler_with_tools(tmp.path(), MediaTools::new(ffmpeg, "ffprobe"));
    let second = tmp.path().join("second.py");
    fs::write(
        &second,
        format!(
            "import pathlib, runpy\npathlib.Path({started:?}).touch()\n\
             runpy.run_path({:?}, run_name='__main__')\n",
            repository_path("engines/watermark-lama/entrypoint.py")
        ),
    )
    .unwrap();
    let jobs = ["first", "second"].map(|id| {
        let root = tmp.path().join(id);
        fs::create_dir(&root).unwrap();
        let mut request = three_stage_request(&root);
        request.job.id = id.into();
        if id == "second" {
            request.stages[0].command.args = vec![second.clone().into_os_string()];
        }
        scheduler.submit(request)
    });
    for job in jobs {
        let result = job.wait().await.unwrap();
        assert_eq!(result.state, JobState::Completed, "{:?}", result.failure);
    }
}

/// Returns the job of every executed stage, in the order of execution.
async fn executed_jobs(updates: &mut mpsc::UnboundedReceiver<JobProgressUpdate>) -> Vec<String> {
    let mut stages: Vec<(String, String)> = Vec::new();
    while let Some(update) = updates.recv().await {
        let stage = (update.job_id, update.stage_id);
        if update.phase != "checkpoint_reused" && stages.last() != Some(&stage) {
            stages.push(stage);
        }
    }
    stages.into_iter().map(|(job, _)| job).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_jobs_resume_while_another_job_runs() {
    if !dependencies_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (scheduler, sqlite, ..) = make_scheduler(tmp.path());
    let broken = tmp.path().join("broken");
    fs::write(&broken, b"").unwrap();
    let restore = tmp.path().join("restore.py");
    fs::write(
        &restore,
        format!(
            "import pathlib, runpy\nassert not pathlib.Path({broken:?}).exists()\n\
             runpy.run_path({:?}, run_name='__main__')\n",
            repository_path("engines/mosaic-kukkiri-kiyo-v4/entrypoint.py")
        ),
    )
    .unwrap();
    let request = |id: &str| {
        let root = tmp.path().join(id);
        fs::create_dir(&root).unwrap();
        let mut request = three_stage_request(&root);
        request.job.id = id.into();
        request.stages[1].command.args = vec![restore.clone().into_os_string()];
        request
    };
    let failed = ["first", "second", "third"].map(|id| scheduler.submit(request(id)));
    for job in failed {
        assert_eq!(job.wait().await.unwrap().state, JobState::Failed);
    }
    assert!(sqlite.list_jobs().unwrap().iter().all(|job| job.resumable));

    fs::remove_file(&broken).unwrap();
    let (tx, mut updates) = mpsc::unbounded_channel();
    let options = || SubmitOptions {
        final_encode: None,
        progress: Some(tx.clone()),
    };
    let mut jobs = vec![scheduler.submit_with_options(request("running"), options())];
    for id in ["second", "third", "first"] {
        jobs.push(scheduler.resume_job(id, options()).unwrap());
    }
    drop(tx);
    for job in jobs {
        let result = job.wait().await.unwrap();
        assert_eq!(result.state, JobState::Completed, "{:?}", result.failure);
    }
    let order = executed_jobs(&mut updates).await;
    assert_eq!(order.len(), 9, "{order:?}");
    assert_eq!(order[0], "running");
    let mut finished = finishing_order(&order);
    // It has one more stage, so a resumed job can use its gaps and finish first.
    finished.retain(|job| *job != "running");
    assert_eq!(finished, ["second", "third", "first"], "{order:?}");
}

#[tokio::test]
async fn custom_stage_order_executes_in_specified_order() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let output_dir = root.path().join("outputs");
    let source_path = make_watermarked_av_source(root.path());
    let (scheduler, sqlite, work_root, _) = make_scheduler(root.path());

    // Pass stages in default order, but request Upscaling -> MosaicRestoration -> WatermarkRemoval.
    let custom_order = StageOrder::new(vec![
        Stage::Upscaling,
        Stage::MosaicRestoration,
        Stage::WatermarkRemoval,
    ])
    .unwrap();
    let request = build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: "job-m3a-custom-order".into(),
        source_media: SourceMedia::new(&source_path).unwrap(),
        clip_range: Some(ClipRange::new(500, 1500).unwrap()),
        stage_order: custom_order,
        stages: vec![
            VideoStageSpec::watermark_lama(
                engine_cmd("engines/watermark-lama/entrypoint.py"),
                WatermarkLamaParams {
                    mask_regions: vec![[0.6, 0.7, 0.25, 0.15]],
                    crop_padding: 24,
                    dry_run_inpaint: true,
                },
            )
            .unwrap(),
            VideoStageSpec::mosaic_kukkiri_kiyo_v4(
                engine_cmd("engines/mosaic-kukkiri-kiyo-v4/entrypoint.py"),
                MosaicKukkiriParams {
                    dry_run_restore: true,
                    ..Default::default()
                },
            )
            .unwrap(),
            VideoStageSpec::upscale_tspan(
                engine_cmd("engines/upscale-tspan/entrypoint.py"),
                UpscaleTspanParams {
                    scale: 2.0,
                    dry_run_upscale: true,
                    ..UpscaleTspanParams::for_tier(HardwareTier::Gb12)
                },
            )
            .unwrap(),
        ],
        output_directory: output_dir,
        private_mode: PrivateMode(false),
        hardware_tier: Some(HardwareTier::Gb12),
        priority: 0,
    })
    .unwrap();

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
    let result = scheduler
        .submit_with_options(
            request,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools: MediaTools::default(),
                }),
                progress: Some(progress_tx),
            },
        )
        .wait()
        .await
        .unwrap();

    assert_eq!(result.state, JobState::Completed);
    assert_eq!(result.attempts.len(), 3);

    let mut stage_sequence = Vec::new();
    while let Ok(update) = progress_rx.try_recv() {
        if update.phase == "stage" && stage_sequence.last() != Some(&update.stage_id) {
            stage_sequence.push(update.stage_id);
        }
    }
    assert_eq!(
        stage_sequence,
        vec!["upscaling", "mosaic-restoration", "watermark-removal"]
    );

    MediaTools::default()
        .verify_artifact(
            &result.outputs[0].path,
            &ArtifactExpectation {
                dimensions: Some((640, 480)),
                video_codec: Some("hevc".into()),
                allowed_video_codecs: None,
                audio_codecs: Some(vec!["aac".into()]),
                duration_ms: Some((1000, 300)),
            },
        )
        .unwrap();
    assert_roi_watermark_changed(&result.outputs[0].path);
    assert_workspace_clean(&work_root);
    let listed = sqlite.list_jobs().unwrap();
    assert_eq!(
        listed[0].stage_order,
        vec![
            Stage::Upscaling,
            Stage::MosaicRestoration,
            Stage::WatermarkRemoval
        ]
    );
    // CI schedules this test on the NVENC runner and runs packet copy on CPU runners too.
    verify_kukkiri_publication(NvencCodec::Hevc).await;
}

const KUKKIRI_IDS: [&str; 2] = ["mosaic-kukkiri-kiyo-ltx-v12", "mosaic-kukkiri-kiyo-v4"];

fn cli_request(root: &Path, id: &str, fault: &str) -> JobRequest {
    let source = make_watermarked_av_source(root);
    fs::write(
        root.join("kukkiri.py"),
        r#"import os, sys
from pathlib import Path
data = Path(sys.argv[2]).read_bytes()
if os.environ["FAULT"] == "truncate":
    data = data[:len(data)*3//5]
elif os.environ["FAULT"] == "fragment":
    data = Path(__file__).with_name("cut.mp4").read_bytes()
Path(sys.argv[sys.argv.index("-o")+1]).write_bytes(data)
"#,
    )
    .unwrap();
    let mut command = engine_cmd(&format!("engines/{id}/entrypoint.py"));
    command.env.insert("PYTHONPATH".into(), root.into());
    command.env.insert("FAULT".into(), fault.into());
    let private = matches!(fault, "exit" | "pipe");
    if private {
        command.args.splice(
            0..0,
            [
                "-c".into(),
                r#"import os, sys, runpy
from pathlib import Path
sys.path.insert(0, str(Path(sys.argv[1]).parents[1] / "sdk"))
import hinomo_ipc
original = hinomo_ipc.EngineSession.progress
def interrupt(self, completed, total, message=None):
    if message == "restore complete":
        Path(os.environ["PYTHONPATH"], "interrupted").touch()
        if os.environ["FAULT"] == "exit":
            os._exit(17)
        raise BrokenPipeError("closed result channel")
    original(self, completed, total, message)
hinomo_ipc.EngineSession.progress = interrupt
runpy.run_path(sys.argv[1], run_name="__main__")"#
                    .into(),
            ],
        );
    }
    build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: "cli".into(),
        source_media: SourceMedia::new(source).unwrap(),
        clip_range: None,
        stage_order: StageOrder::new(vec![Stage::MosaicRestoration]).unwrap(),
        stages: vec![VideoStageSpec::custom(
            Stage::MosaicRestoration,
            id,
            command,
            Default::default(),
        )],
        output_directory: root.join("outputs"),
        private_mode: PrivateMode(private),
        hardware_tier: None,
        priority: 0,
    })
    .unwrap()
}

fn h264_options(media_tools: MediaTools) -> SubmitOptions {
    SubmitOptions {
        final_encode: Some(FinalEncodeConfig {
            codec: NvencCodec::H264,
            media_tools,
        }),
        progress: None,
    }
}

#[tokio::test]
async fn both_kukkiri_adapters_reject_truncated_faststart_mp4() {
    if !dependencies_available() {
        return;
    }
    for id in KUKKIRI_IDS {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, sqlite, _, _) = make_scheduler(root.path());
        let request = cli_request(root.path(), id, "truncate");
        let result = scheduler.submit(request).wait().await.unwrap();
        assert_eq!(result.state, JobState::Failed, "{id}");
        assert!(
            matches!(&result.attempts[0].disposition,
            AttemptDisposition::Failed { message, .. } if message.contains("invalid restored.mp4")),
            "{id}: {:?}",
            result.attempts
        );
        assert!(sqlite.checkpoints("cli").unwrap().is_empty());
    }
}

#[tokio::test]
async fn both_private_kukkiri_adapters_recover_after_exit_and_broken_pipe() {
    if !dependencies_available() {
        return;
    }
    for id in KUKKIRI_IDS {
        for fault in ["exit", "pipe"] {
            let root = tempfile::tempdir().unwrap();
            let (scheduler, sqlite, _, _) = make_scheduler(root.path());
            let request = cli_request(root.path(), id, fault);
            let original = packet_hash(request.job.source_media.path(), "0:v:0");
            let output = request.job.output_directory.clone();
            let result = scheduler
                .submit_with_options(request, h264_options(MediaTools::default()))
                .wait()
                .await
                .unwrap();
            assert!(root.path().join("interrupted").is_file(), "{id} {fault}");
            assert_eq!(result.state, JobState::Failed);
            drop(scheduler);
            let (scheduler, _, _, _) = make_scheduler(root.path());
            let manager = scheduler.private_workspaces();
            let mut sessions = manager.recoverable_sessions().unwrap();
            assert_eq!(sessions.len(), 1, "{id} {fault}");
            let session = sessions.pop().unwrap();
            let checkpoint = session.checkpoint.unwrap();
            assert!(checkpoint.blocked.is_none());
            let hinomo_runtime::privacy::RecoveryStage::Restored(path) = checkpoint.stage else {
                panic!("missing merged video");
            };
            assert!(path.ends_with("restored.mp4"));
            assert_eq!(packet_hash(&path, "0:v:0"), original);
            let recovery = manager
                .recovery_session(&session.session_id)
                .unwrap()
                .unwrap();
            let retry = scheduler
                .submit_restored(
                    "retry".into(),
                    &output,
                    recovery,
                    h264_options(MediaTools::default()),
                )
                .unwrap()
                .wait()
                .await
                .unwrap();
            assert_eq!(retry.state, JobState::Completed, "{:?}", retry.failure);
            assert_eq!(packet_hash(&retry.outputs[0].path, "0:v:0"), original);
            assert!(!path.exists());
            assert!(manager.recoverable_sessions().unwrap().is_empty());
            assert!(sqlite.list_jobs().unwrap().is_empty());
        }
    }
}

#[tokio::test]
async fn private_v4_submit_publishes_directly_without_final_encode() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (scheduler, sqlite, _, _) = make_scheduler(root.path());
    let mut request = cli_request(root.path(), KUKKIRI_IDS[1], "none");
    request.job.private_mode = PrivateMode(true);
    let source = fs::read(request.job.source_media.path()).unwrap();
    let result = scheduler.submit(request).wait().await.unwrap();
    assert_eq!(result.state, JobState::Completed, "{:?}", result.failure);
    assert_eq!(result.attempts.len(), 1);
    assert_eq!(fs::read(&result.outputs[0].path).unwrap(), source);
    assert_eq!(scheduler.private_jobs().unwrap(), 0);
    assert!(scheduler
        .private_workspaces()
        .recoverable_sessions()
        .unwrap()
        .is_empty());
    assert!(sqlite.list_jobs().unwrap().is_empty());
}

#[tokio::test]
async fn four_minute_loss_is_rejected_by_python_rust_and_private_recovery() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (scheduler, _, _, _) = make_scheduler(root.path());
    let (full, cut) = fragmented_pair(root.path(), 240);
    let check = Command::new(python())
        .args([
            "-c",
            r#"import sys, threading, av
sys.path.insert(0, sys.argv[1])
from kukkiri_output import validate_video
for path, count in [(sys.argv[2], 5760), (sys.argv[3], 5664)]:
    with av.open(path) as source:
        assert sum(1 for _ in source.decode(video=0)) == count
cancel = threading.Event()
assert validate_video(sys.argv[2], av, cancel, expected_duration_s=240)
try:
    validate_video(sys.argv[3], av, cancel, expected_duration_s=240)
except ValueError as exc:
    assert "duration" in str(exc)
else:
    raise AssertionError("accepted 236s instead of 240s")"#,
        ])
        .arg(repository_path("engines/sdk"))
        .arg(&full)
        .arg(&cut)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let tools = MediaTools::default();
    let bounds = tools
        .probe(&full)
        .unwrap()
        .expected_duration_bounds(None)
        .unwrap();
    assert_eq!(bounds, (239500, 240500));
    assert!(tools
        .verify_artifact(
            &cut,
            &ArtifactExpectation {
                duration_ms: Some(bounds),
                ..Default::default()
            }
        )
        .is_err());

    let mut request = cli_request(root.path(), KUKKIRI_IDS[1], "exit");
    request.job.source_media = SourceMedia::new(&full).unwrap();
    let output = request.job.output_directory.clone();
    let result = scheduler
        .submit_with_options(request, h264_options(tools.clone()))
        .wait()
        .await
        .unwrap();
    assert_eq!(result.state, JobState::Failed);
    assert!(root.path().join("interrupted").exists());
    let manager = scheduler.private_workspaces();
    let session = manager.recoverable_sessions().unwrap().pop().unwrap();
    let hinomo_runtime::privacy::RecoveryStage::Restored(path) = session.checkpoint.unwrap().stage
    else {
        panic!("missing recovery video")
    };
    fs::copy(&cut, &path).unwrap();
    let recovery = manager
        .recovery_session(&session.session_id)
        .unwrap()
        .unwrap();
    let retry = scheduler
        .submit_restored("retry".into(), &output, recovery, h264_options(tools))
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert_eq!(retry.state, JobState::Failed);
    assert!(retry.outputs.is_empty());
    assert!(path.is_file());
}

#[tokio::test]
async fn ltx_accepts_mkv_with_subtitles_outlasting_video() {
    if !dependencies_available() {
        return;
    }
    for tagged in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, _, work, _) = make_scheduler(root.path());
        let mut request = cli_request(root.path(), KUKKIRI_IDS[0], "none");
        let sub = root.path().join("long.srt");
        let source = root.path().join("source.mkv");
        fs::write(&sub, "1\n00:00:08,500 --> 00:00:11,000\nEnd\n").unwrap();
        assert!(Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=24:duration=10",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=10:sample_rate=48000",
                "-i"
            ])
            .arg(&sub)
            .args(["-c:v", "libx264", "-c:a", "aac", "-c:s", "srt"])
            .arg(&source)
            .status()
            .unwrap()
            .success());
        if !tagged {
            // The Matroska muxer writes DURATION even with -map_metadata -1.
            let mut bytes = fs::read(&source).unwrap();
            while let Some(pos) = bytes.windows(8).position(|w| w == b"DURATION") {
                bytes[pos..pos + 8].copy_from_slice(b"UNTAGGED");
            }
            fs::write(&source, bytes).unwrap();
        }
        let tools = MediaTools::default();
        let info = tools.probe(&source).unwrap();
        assert_eq!(info.duration_seconds, 11.0);
        assert_eq!(info.subtitle_codecs, ["subrip"]);
        assert_eq!(info.video_duration_ms, tagged.then_some(10000));
        let expected = ArtifactExpectation {
            duration_ms: Some((9500, 10500)),
            ..Default::default()
        };
        tools.verify_artifact(&source, &expected).unwrap();
        request.job.source_media = SourceMedia::new(&source).unwrap();
        let result = scheduler
            .submit_with_options(request, h264_options(tools.clone()))
            .wait()
            .await
            .unwrap();
        assert_eq!(
            result.state,
            JobState::Completed,
            "tagged={tagged}: {:?}",
            result.failure
        );
        let output = &result.outputs[0].path;
        let final_info = tools.verify_artifact(output, &expected).unwrap();
        assert_eq!(final_info.video_duration_ms, Some(10000));
        assert_eq!(final_info.audio_codecs, ["aac"]);
        let check = Command::new(python())
            .args([
                "-c",
                r#"import sys, av, threading
sys.path.insert(0, sys.argv[1])
from kukkiri_output import video_duration_s, validate_video
with av.open(sys.argv[2]) as container:
    stream = container.streams.video[0]
    assert not stream.duration and not stream.frames
    assert ("DURATION" in stream.metadata) == (sys.argv[4] == "true")
    expected = video_duration_s(container, stream)
    assert abs(expected - 10) < 0.05, expected
assert validate_video(sys.argv[3], av, threading.Event(), expected_duration_s=expected)"#,
            ])
            .arg(repository_path("engines/sdk"))
            .arg(&source)
            .arg(output)
            .arg(tagged.to_string())
            .output()
            .unwrap();
        assert!(
            check.status.success(),
            "{}",
            String::from_utf8_lossy(&check.stderr)
        );
        assert_workspace_clean(&work);
    }
}

fn fragmented_pair(root: &Path, seconds: u64) -> (PathBuf, PathBuf) {
    let full = root.join("full.mp4");
    let cut = root.join("cut.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size=96x64:rate=24:duration={seconds}"),
            "-c:v",
            "libx264",
            "-g",
            "48",
            "-bf",
            "0",
            "-sc_threshold",
            "0",
            "-movflags",
            "frag_keyframe+empty_moov"
        ])
        .arg(&full)
        .status()
        .unwrap()
        .success());
    let data = fs::read(&full).unwrap();
    let mut offset = 0;
    let mut fragments = Vec::new();
    while offset < data.len() {
        let size = u32::from_be_bytes(data[offset..offset + 4].try_into().unwrap()) as usize;
        assert!(size >= 8);
        if &data[offset + 4..offset + 8] == b"moof" {
            fragments.push(offset);
        }
        offset += size;
    }
    assert_eq!(fragments.len() as u64, seconds / 2);
    fs::write(&cut, &data[..fragments[fragments.len() - 2]]).unwrap();
    let tools = MediaTools::default();
    assert_eq!(
        tools.probe(&full).unwrap().video_duration_ms,
        Some(seconds * 1000)
    );
    assert_eq!(
        tools.probe(&cut).unwrap().video_duration_ms,
        Some((seconds - 4) * 1000)
    );
    (full, cut)
}

#[test]
fn edit_list_discard_packets_are_valid_but_missing_fragments_are_not() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (full, cut) = fragmented_pair(root.path(), 10);
    let edited = root.path().join("edited.mp4");
    assert!(Command::new("ffmpeg")
        .args(["-v", "error", "-ss", "0.5", "-i"])
        .arg(&full)
        .args(["-c:v", "copy"])
        .arg(&edited)
        .status()
        .unwrap()
        .success());
    let tools = MediaTools::default();
    let probed = tools.probe(&edited).unwrap();
    assert_eq!(probed.video_frames, Some(240));
    let decoded = tools.strict_decode_command(&edited).output().unwrap();
    assert!(String::from_utf8_lossy(&decoded.stdout).contains("frame=228\n"));
    assert!(!probed.has_all_frames(&decoded).unwrap());
    let packets = tools.packet_count_command(&edited).output().unwrap();
    probed.validate_packets(&packets).unwrap();
    let longer = hinomo_media::MediaInfo {
        video_frames: Some(241),
        ..probed
    };
    assert!(longer.validate_packets(&packets).is_err());
    let info = tools
        .verify_artifact(
            &edited,
            &ArtifactExpectation {
                duration_ms: Some((9450, 9550)),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(info.video_duration_ms, Some(9500));
    let target = tools
        .probe(&full)
        .unwrap()
        .expected_duration_bounds(None)
        .unwrap();
    assert!(tools
        .verify_artifact(
            &cut,
            &ArtifactExpectation {
                duration_ms: Some(target),
                ..Default::default()
            }
        )
        .is_err());
    let check = Command::new(python())
        .args([
            "-c",
            r#"import sys, threading, av
sys.path.insert(0, sys.argv[1])
from kukkiri_output import validate_video
cancel = threading.Event()
with av.open(sys.argv[2]) as source:
    assert sum(p.is_discard for p in source.demux(video=0)) == 12
assert validate_video(sys.argv[2], av, cancel, expected_duration_s=9.5)
with av.open(sys.argv[3]) as source:
    assert sum(1 for frame in source.decode(video=0)) == 144
try:
    validate_video(sys.argv[3], av, cancel, expected_duration_s=10)
except ValueError as exc:
    assert "duration" in str(exc)
else:
    raise AssertionError("accepted missing fragments")"#,
        ])
        .arg(repository_path("engines/sdk"))
        .arg(&edited)
        .arg(&cut)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[tokio::test]
async fn both_kukkiri_adapters_reject_missing_fragments_against_cli_input() {
    if !dependencies_available() {
        return;
    }
    for id in KUKKIRI_IDS {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, sqlite, _, _) = make_scheduler(root.path());
        let (full, _) = fragmented_pair(root.path(), 10);
        let mut request = cli_request(root.path(), id, "fragment");
        request.job.source_media = SourceMedia::new(full).unwrap();
        let result = scheduler.submit(request).wait().await.unwrap();
        assert!(
            matches!(&result.attempts[0].disposition,AttemptDisposition::Failed { message, .. } if message.contains("invalid restored.mp4")),
            "{id}: {:?}",
            result.attempts
        );
        assert!(sqlite.checkpoints("cli").unwrap().is_empty());
    }
}

#[tokio::test]
async fn truncated_stage_cannot_replace_good_checkpoint_and_resume_falls_back() {
    check_checkpoint_fallback(None).await;
}

#[tokio::test]
async fn missing_fragments_preserve_stage_zero_and_force_fallback() {
    check_checkpoint_fallback(Some(10)).await;
}

#[tokio::test]
async fn four_minute_fragment_loss_preserves_previous_checkpoint_and_forces_fallback() {
    check_checkpoint_fallback(Some(240)).await;
}

async fn check_checkpoint_fallback(fragmented_seconds: Option<u64>) {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (scheduler, sqlite, _, _) = make_scheduler(root.path());
    let mut request = three_stage_request(root.path());
    request.job.clip_range = None;
    request.stages.pop();
    request.job.stage_order =
        StageOrder::new(vec![Stage::WatermarkRemoval, Stage::MosaicRestoration]).unwrap();
    request.set_checkpoint_mode(CheckpointMode::NearLosslessNvenc);
    let id = request.job.id.clone();
    let tools = MediaTools::default();
    let damaged = if let Some(seconds) = fragmented_seconds {
        let (full, cut) = fragmented_pair(root.path(), seconds);
        request.job.source_media = SourceMedia::new(full).unwrap();
        cut
    } else {
        let path = root.path().join("cut.mp4");
        let bytes = fs::read(request.job.source_media.path()).unwrap();
        fs::write(&path, &bytes[..bytes.len() * 3 / 5]).unwrap();
        assert_eq!(tools.probe(&path).unwrap().duration_seconds, 3.0);
        assert!(tools
            .verify_artifact(&path, &ArtifactExpectation::default())
            .is_err());
        path
    };
    request.stages[1].command.args = vec![
        "-c".into(),
        r#"import sys, shutil
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import hinomo_ipc
session = hinomo_ipc.EngineSession()
spec = session.receive_run()
session.emit("ready")
fixture = Path(sys.argv[2])
shutil.copyfile(fixture if fixture.exists() else spec["source_media"], spec["output_path"])
session.result(spec["output_path"])"#
            .into(),
        repository_path("engines/sdk").into_os_string(),
        damaged.clone().into_os_string(),
    ];
    let result = scheduler.submit(request).wait().await.unwrap();
    assert_eq!(result.state, JobState::Failed);
    assert_eq!(result.attempts.len(), 2);
    let saved = sqlite.checkpoints(&id).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].stage_id, "watermark-removal");
    tools
        .verify_artifact(&saved[0].path, &ArtifactExpectation::default())
        .unwrap();
    let late = saved[0].path.with_file_name("mosaic-kukkiri-kiyo-v4.mp4");
    fs::rename(damaged, &late).unwrap();
    rusqlite::Connection::open(root.path().join("state.sqlite"))
        .unwrap()
        .execute(
            "INSERT INTO checkpoints(job_id,stage_id,path) VALUES(?1,'mosaic-restoration',?2)",
            rusqlite::params![id, late.to_string_lossy()],
        )
        .unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let resumed = scheduler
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
    assert_eq!(resumed.state, JobState::Completed);
    assert_eq!(resumed.attempts.len(), 1);
    let reused: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|e| e.phase == "checkpoint_reused")
        .map(|e| e.stage_id)
        .collect();
    assert_eq!(reused, ["watermark-removal"]);
    tools
        .verify_artifact(&resumed.outputs[0].path, &ArtifactExpectation::default())
        .unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn final_copy_rejects_truncated_output_even_if_muxer_returns_success() {
    check_damaged_mux(None).await;
}

#[cfg(windows)]
#[tokio::test]
async fn ten_second_audio_cannot_mask_six_second_fragmented_video() {
    check_damaged_mux(Some(10)).await;
}

#[cfg(windows)]
#[tokio::test]
async fn four_minute_audio_does_not_mask_four_seconds_of_video_loss() {
    check_damaged_mux(Some(240)).await;
}

#[cfg(windows)]
async fn check_damaged_mux(fragmented_seconds: Option<u64>) {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (scheduler, sqlite, _, _) = make_scheduler(root.path());
    let mut request = cli_request(root.path(), KUKKIRI_IDS[0], "none");
    if let Some(seconds) = fragmented_seconds {
        let (full, cut) = fragmented_pair(root.path(), seconds);
        let short = root.path().join("short.mp4");
        let source = root.path().join("source.mp4");
        for (input, output) in [(&cut, &short), (&full, &source)] {
            assert!(Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(input)
                .args([
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("sine=duration={seconds}"),
                    "-c:v",
                    "copy",
                    "-c:a",
                    "aac"
                ])
                .arg(output)
                .status()
                .unwrap()
                .success());
        }
        let info = MediaTools::default().probe(&short).unwrap();
        assert_eq!(info.video_duration_ms, Some((seconds - 4) * 1000));
        assert!((info.duration_seconds - seconds as f64).abs() < 0.1);
        request.job.source_media = SourceMedia::new(source).unwrap();
    }
    let shim = root.path().join("mux.cmd");
    let script = root.path().join("mux.py");
    fs::write(
        &script,
        r#"from pathlib import Path
import sys, subprocess
if "-xerror" in sys.argv:
    sys.exit(subprocess.call(["ffmpeg", *sys.argv[1:]]))
assert sys.argv[sys.argv.index("-c:v")+1] == "copy"
data = Path(sys.argv[sys.argv.index("-i")+1]).read_bytes()
short = Path(__file__).with_name("short.mp4")
Path(sys.argv[-1]).write_bytes(short.read_bytes() if short.exists() else data[:len(data)*3//5])
Path(__file__).with_suffix(".ran").touch()
"#,
    )
    .unwrap();
    fs::write(
        &shim,
        format!(
            "@echo off\r\n\"{}\" \"{}\" %*\r\n",
            python().display(),
            script.display()
        ),
    )
    .unwrap();
    let result = scheduler
        .submit_with_options(request, h264_options(MediaTools::new(shim, "ffprobe")))
        .wait()
        .await
        .unwrap();
    assert!(script.with_extension("ran").is_file());
    assert_eq!(result.state, JobState::Failed);
    assert!(result.outputs.is_empty());
    assert_eq!(
        fs::read_dir(root.path().join("outputs")).unwrap().count(),
        0
    );
    let saved = sqlite.checkpoints("cli").unwrap();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].path.is_file());
}

fn wmv_restore_request(root: &Path, private: bool) -> JobRequest {
    let source = root.join("original-audio.wmv");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=480:sample_rate=48000:duration=3",
            "-c:v",
            "wmv2",
            "-c:a",
            "wmav2",
        ])
        .arg(&source)
        .status()
        .unwrap()
        .success());
    let info = MediaTools::default().probe(&source).unwrap();
    assert_eq!(info.video_codec, "wmv2");
    assert_eq!(info.audio_codecs, ["wmav2"]);
    build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: "wmv".into(),
        source_media: SourceMedia::new(&source).unwrap(),
        clip_range: None,
        stage_order: StageOrder::new(vec![Stage::MosaicRestoration]).unwrap(),
        stages: vec![VideoStageSpec::mosaic_kukkiri_ltx(
            engine_cmd("engines/mosaic-kukkiri-kiyo-ltx-v12/entrypoint.py"),
            MosaicKukkiriLtxParams {
                dry_run_restore: true,
                ..Default::default()
            },
        )
        .unwrap()],
        output_directory: root.join("outputs"),
        private_mode: PrivateMode(private),
        hardware_tier: None,
        priority: 0,
    })
    .unwrap()
}

fn assert_aac_output(result: &hinomo_runtime::scheduler::JobResult, codec: NvencCodec) {
    assert_eq!(result.state, JobState::Completed, "{:?}", result.failure);
    let path = &result.outputs[0].path;
    assert_eq!(path.extension().unwrap(), "mp4");
    let info = MediaTools::default().probe(path).unwrap();
    assert_eq!(info.video_codec, codec.codec_name());
    assert_eq!(info.audio_codecs, ["aac"]);
    assert!((info.duration_seconds - 3.0).abs() < 0.2);
    assert!(Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-f", "null", "-"])
        .status()
        .unwrap()
        .success());
}

#[tokio::test]
async fn wmv_audio_becomes_aac_with_hevc_nvenc() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (scheduler, _, work, _) = make_scheduler(root.path());
    let request = wmv_restore_request(root.path(), false);
    let result = scheduler
        .submit_with_options(
            request,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools: MediaTools::default(),
                }),
                progress: None,
            },
        )
        .wait()
        .await
        .unwrap();
    assert_aac_output(&result, NvencCodec::Hevc);
    assert_workspace_clean(&work);
}

fn failing_audio_muxer(root: &Path) -> MediaTools {
    let script = root.join("old_muxer.py");
    fs::write(
        &script,
        r#"import subprocess, sys
args = sys.argv[1:]
assert args[args.index("-c:v")+1] == "copy"
i = args.index("-c:a")
assert args[i:i+4] == ["-c:a", "aac", "-b:a", "256k"]
args[i:i+4] = ["-c:a", "copy"]
failed = subprocess.run(["ffmpeg", *args], capture_output=True)
assert failed.returncode != 0
sys.stderr.buffer.write(b"noise\n" * 180000)
sys.stderr.buffer.write(failed.stderr)
print("WMV_MUX_FAILURE", args[args.index("-i", args.index("-i")+1)+1], file=sys.stderr)
sys.exit(1)
"#,
    )
    .unwrap();
    #[cfg(windows)]
    let wrapper = {
        let path = root.join("old_muxer.cmd");
        fs::write(
            &path,
            format!(
                "@echo off\r\n\"{}\" \"{}\" %*\r\n",
                python().display(),
                script.display()
            ),
        )
        .unwrap();
        path
    };
    #[cfg(unix)]
    let wrapper = {
        use std::os::unix::fs::PermissionsExt;
        let path = root.join("old_muxer");
        fs::write(
            &path,
            format!(
                "#!/bin/sh\nexec \"{}\" \"{}\" \"$@\"\n",
                python().display(),
                script.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    };
    MediaTools::new(wrapper, "ffprobe")
}

#[tokio::test]
async fn wmv_resume_copies_video_converts_audio_and_redacts_private_mux_errors() {
    if !dependencies_available() {
        return;
    }
    for private in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, sqlite, work, _) = make_scheduler(root.path());
        let request = wmv_restore_request(root.path(), private);
        let out = request.job.output_directory.clone();
        let failed = tokio::time::timeout(
            Duration::from_secs(30),
            scheduler
                .submit_with_options(request, h264_options(failing_audio_muxer(root.path())))
                .wait(),
        )
        .await
        .expect("FFmpeg stderr deadlock")
        .unwrap();
        assert_eq!(failed.state, JobState::Failed);
        assert!(failed.outputs.is_empty());
        let failure = failed.failure.unwrap();
        assert!(failure.contains("FFmpeg final output failed"), "{failure}");
        assert!(failure.chars().count() <= 260);
        assert_eq!(failure.contains("wmav2"), !private, "{failure}");
        assert_eq!(failure.contains("WMV_MUX_FAILURE"), !private);
        assert!(!failure.contains("noise"));
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
        drop(scheduler);
        let (scheduler, _, _, _) = make_scheduler(root.path());
        let options = h264_options(MediaTools::default());
        let (video, retry) = if private {
            assert!(!failure.contains("original-audio.wmv"));
            assert!(!failure.contains(root.path().to_str().unwrap()));
            assert!(sqlite.list_jobs().unwrap().is_empty());
            let manager = scheduler.private_workspaces();
            let session = manager.recoverable_sessions().unwrap().pop().unwrap();
            let hinomo_runtime::privacy::RecoveryStage::Restored(path) =
                session.checkpoint.unwrap().stage
            else {
                panic!("missing private checkpoint");
            };
            let recovery = manager
                .recovery_session(&session.session_id)
                .unwrap()
                .unwrap();
            (
                packet_hash(&path, "0:v:0"),
                scheduler
                    .submit_restored("retry".into(), &out, recovery, options)
                    .unwrap(),
            )
        } else {
            let saved = sqlite.checkpoints("wmv").unwrap();
            assert_eq!(saved.len(), 1);
            (
                packet_hash(&saved[0].path, "0:v:0"),
                scheduler.resume_job("wmv", options).unwrap(),
            )
        };
        let result = retry.wait().await.unwrap();
        assert!(result.attempts.is_empty());
        assert_aac_output(&result, NvencCodec::H264);
        assert_eq!(packet_hash(&result.outputs[0].path, "0:v:0"), video);
        assert!(sqlite.checkpoints("wmv").unwrap().is_empty());
        assert!(scheduler
            .private_workspaces()
            .recoverable_sessions()
            .unwrap()
            .is_empty());
        assert_workspace_clean(&work);
    }
}

fn packet_hash(path: &Path, stream: &str) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args([
            "-map", stream, "-c", "copy", "-f", "hash", "-hash", "sha256", "-",
        ])
        .output()
        .unwrap();
    assert!(output.status.success() && output.stdout.starts_with(b"SHA256="));
    output.stdout
}

#[tokio::test]
async fn kukkiri_h264_publication_copies_video_and_audio_packets() {
    if dependencies_available() {
        verify_kukkiri_publication(NvencCodec::H264).await;
    }
}

async fn verify_kukkiri_publication(codec: NvencCodec) {
    for dry_run in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, sqlite, work_root, _) = make_scheduler(root.path());
        let source = make_watermarked_av_source(root.path());
        let mut command = engine_cmd("engines/mosaic-kukkiri-kiyo-ltx-v12/entrypoint.py");
        if !dry_run {
            fs::write(
                root.path().join("kukkiri.py"),
                r#"import shutil, sys
assert sys.argv[1] == "restore"
shutil.copyfile(sys.argv[2], sys.argv[sys.argv.index("-o")+1])
"#,
            )
            .unwrap();
            command.env.insert("PYTHONPATH".into(), root.path().into());
        }
        let request = build_video_pipeline_job(VideoPipelineJobSpec {
            job_id: "kukkiri".into(),
            source_media: SourceMedia::new(&source).unwrap(),
            clip_range: None,
            stage_order: StageOrder::new(vec![Stage::MosaicRestoration]).unwrap(),
            stages: vec![VideoStageSpec::mosaic_kukkiri_ltx(
                command,
                MosaicKukkiriLtxParams {
                    dry_run_restore: dry_run,
                    ..Default::default()
                },
            )
            .unwrap()],
            output_directory: root.path().join("outputs"),
            private_mode: PrivateMode(false),
            hardware_tier: None,
            priority: 0,
        })
        .unwrap();
        let options = |media_tools| SubmitOptions {
            final_encode: Some(FinalEncodeConfig { codec, media_tools }),
            progress: None,
        };
        let failed = scheduler
            .submit_with_options(
                request,
                options(MediaTools::new(
                    root.path().join("missing-encoder"),
                    "ffprobe",
                )),
            )
            .wait()
            .await
            .unwrap();
        assert_eq!(failed.state, JobState::Failed);
        let saved = sqlite.checkpoints("kukkiri").unwrap();
        assert_eq!(saved.len(), 1, "{:?}", failed.attempts);
        let checkpoint = &saved[0].path;
        assert!(checkpoint.ends_with("mosaic-kukkiri-kiyo-ltx-v12.mp4"));
        let video = packet_hash(checkpoint, "0:v:0");
        if !dry_run {
            assert_eq!(video, packet_hash(&source, "0:v:0"));
        }
        let published = scheduler
            .resume_job("kukkiri", options(MediaTools::default()))
            .unwrap()
            .wait()
            .await
            .unwrap();
        assert_eq!(
            published.state,
            JobState::Completed,
            "{:?}",
            published.failure
        );
        assert!(published.attempts.is_empty());
        let path = &published.outputs[0].path;
        assert_eq!(
            MediaTools::default().probe(path).unwrap().video_codec,
            codec.codec_name()
        );
        assert_eq!(
            packet_hash(path, "0:v:0") == video,
            codec == NvencCodec::H264
        );
        assert_eq!(packet_hash(path, "0:a:0"), packet_hash(&source, "0:a:0"));
        assert!(sqlite.checkpoints("kukkiri").unwrap().is_empty());
        assert_workspace_clean(&work_root);
    }
}

#[tokio::test]
async fn interrupted_stage_two_resumes_without_reexecuting_stage_one() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let output_dir = root.path().join("outputs");
    let source_path = make_watermarked_av_source(root.path());
    let (scheduler, sqlite, work_root, _) = make_scheduler(root.path());

    // Wrapper 1: logs every invocation of Stage 1 and delegates cleanly to real watermark-lama.
    let stage1_log = root.path().join("stage1_calls.log");
    let stage1_wrapper = root.path().join("stage1_wrapper.py");
    fs::write(
        &stage1_wrapper,
        format!(
            r#"
import runpy
from pathlib import Path
with Path({log:?}).open("a", encoding="utf-8") as handle:
    handle.write("run\n")
runpy.run_path({target:?}, run_name="__main__")
"#,
            log = stage1_log.to_string_lossy(),
            target = repository_path("engines/watermark-lama/entrypoint.py").to_string_lossy(),
        ),
    )
    .unwrap();

    // Wrapper 2: fails while sentinel exists; once removed, logs invocation and runs real mosaic engine.
    let stage2_flag = root.path().join("fail_stage2.flag");
    let stage2_log = root.path().join("stage2_calls.log");
    fs::write(&stage2_flag, b"fail-once").unwrap();
    let stage2_wrapper = root.path().join("stage2_wrapper.py");
    fs::write(
        &stage2_wrapper,
        format!(
            r#"
import runpy, sys
from pathlib import Path
if Path({flag:?}).exists():
    sys.path.insert(0, {sdk:?})
    import hinomo_ipc
    session = hinomo_ipc.EngineSession()
    session.receive_run()
    session.emit("ready")
    session.error("ENGINE_CRASH", "injected stage 2 failure")
    raise SystemExit(1)
with Path({log:?}).open("a", encoding="utf-8") as handle:
    handle.write("run\n")
runpy.run_path({target:?}, run_name="__main__")
"#,
            flag = stage2_flag.to_string_lossy(),
            sdk = repository_path("engines/sdk").to_string_lossy(),
            log = stage2_log.to_string_lossy(),
            target =
                repository_path("engines/mosaic-kukkiri-kiyo-v4/entrypoint.py").to_string_lossy(),
        ),
    )
    .unwrap();

    let clip = ClipRange::new(500, 2000).unwrap();
    let job_id = "job-m3a-resume-3stage";
    let request = build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: job_id.into(),
        source_media: SourceMedia::new(&source_path).unwrap(),
        clip_range: Some(clip),
        stage_order: StageOrder::default(),
        stages: vec![
            VideoStageSpec::watermark_lama(
                EngineCommand {
                    env: Default::default(),
                    program: python(),
                    args: vec![stage1_wrapper.into_os_string()],
                },
                WatermarkLamaParams {
                    mask_regions: vec![[0.6, 0.7, 0.25, 0.15]],
                    crop_padding: 16,
                    dry_run_inpaint: true,
                },
            )
            .unwrap(),
            VideoStageSpec::mosaic_kukkiri_kiyo_v4(
                EngineCommand {
                    env: Default::default(),
                    program: python(),
                    args: vec![stage2_wrapper.into_os_string()],
                },
                MosaicKukkiriParams {
                    dry_run_restore: true,
                    ..Default::default()
                },
            )
            .unwrap(),
            VideoStageSpec::upscale_tspan(
                engine_cmd("engines/upscale-tspan/entrypoint.py"),
                UpscaleTspanParams {
                    scale: 2.0,
                    dry_run_upscale: true,
                    ..Default::default()
                },
            )
            .unwrap(),
        ],
        output_directory: output_dir,
        private_mode: PrivateMode(false),
        hardware_tier: Some(HardwareTier::Gb16),
        priority: 0,
    })
    .unwrap();

    // First run: Stage 1 completes and checkpoints; Stage 2 fails.
    let first = scheduler
        .submit_with_options(
            request,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools: MediaTools::default(),
                }),
                progress: None,
            },
        )
        .wait()
        .await
        .unwrap();
    assert_eq!(first.state, JobState::Failed);
    assert_eq!(first.attempts.len(), 2);
    assert_eq!(
        fs::read_to_string(&stage1_log).unwrap().lines().count(),
        1,
        "Stage 1 must have executed exactly once"
    );
    assert!(!stage2_log.exists());

    // Checkpoints and resumable summary must reflect Stage 1 completed.
    let checkpoints = sqlite.checkpoints(job_id).unwrap();
    assert_eq!(checkpoints.len(), 1);
    assert_eq!(checkpoints[0].stage_id, "watermark-removal");
    assert!(checkpoints[0].path.is_file());

    let listed_failed = sqlite.list_jobs().unwrap();
    assert_eq!(listed_failed.len(), 1);
    assert_eq!(listed_failed[0].id, job_id);
    assert_eq!(listed_failed[0].state, "failed");
    assert_eq!(
        listed_failed[0].completed_stages,
        vec![Stage::WatermarkRemoval]
    );
    assert_eq!(
        listed_failed[0].stage_order,
        vec![
            Stage::WatermarkRemoval,
            Stage::MosaicRestoration,
            Stage::Upscaling
        ]
    );
    assert!(listed_failed[0].resumable);

    // Clear Stage 2 failure sentinel and resume via Scheduler::resume_job.
    fs::remove_file(&stage2_flag).unwrap();
    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
    let resumed = scheduler
        .resume_job(
            job_id,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools: MediaTools::default(),
                }),
                progress: Some(progress_tx),
            },
        )
        .unwrap()
        .wait()
        .await
        .unwrap();

    assert_eq!(resumed.state, JobState::Completed);
    assert_eq!(
        resumed.attempts.len(),
        2,
        "only Stage 2 and Stage 3 should run on resume"
    );
    assert_eq!(
        fs::read_to_string(&stage1_log).unwrap().lines().count(),
        1,
        "Stage 1 must NOT be re-executed on resume"
    );
    assert_eq!(fs::read_to_string(&stage2_log).unwrap().lines().count(), 1);

    let mut reused_stages = Vec::new();
    while let Ok(update) = progress_rx.try_recv() {
        if update.phase == "checkpoint_reused" {
            reused_stages.push(update.stage_id);
        }
    }
    assert_eq!(reused_stages, vec!["watermark-removal"]);

    MediaTools::default()
        .verify_artifact(
            &resumed.outputs[0].path,
            &ArtifactExpectation {
                dimensions: Some((640, 480)),
                video_codec: Some("hevc".into()),
                allowed_video_codecs: None,
                audio_codecs: Some(vec!["aac".into()]),
                duration_ms: Some((1500, 300)),
            },
        )
        .unwrap();
    assert_roi_watermark_changed(&resumed.outputs[0].path);

    // Cleanup invariant after resume completion.
    assert!(sqlite.checkpoints(job_id).unwrap().is_empty());
    assert_workspace_clean(&work_root);
    let listed_done = sqlite.list_jobs().unwrap();
    assert_eq!(listed_done[0].state, "completed");
    assert_eq!(listed_done[0].completed_stages, listed_done[0].stage_order);
    assert!(!listed_done[0].resumable);

    // Completed or non-existent (including Private Mode) jobs cannot be resumed.
    assert!(matches!(
        scheduler.resume_job(job_id, SubmitOptions::default()),
        Err(SchedulerError::NotResumable)
    ));
    assert!(matches!(
        scheduler.resume_job("private-job-never-persisted", SubmitOptions::default()),
        Err(SchedulerError::NotResumable)
    ));
}

#[tokio::test]
async fn hardware_tier_detection_presets_and_tspan_oom_tile_backoff() {
    if !dependencies_available() {
        return;
    }

    // 1) HardwareTier detection helper (success + failure fallback).
    let detected16 = detect_hardware_tier(&FixedGpu {
        total_mb: 16303,
        free_mb: 11200,
    })
    .await
    .unwrap();
    assert_eq!(detected16.tier, HardwareTier::Gb16);
    assert_eq!(detected16.total_vram_mb, 16303);
    assert_eq!(detected16.available_vram_mb, 11200);

    let detected8 = detect_hardware_tier(&FixedGpu {
        total_mb: 8192,
        free_mb: 7500,
    })
    .await
    .unwrap();
    assert_eq!(detected8.tier, HardwareTier::Gb8);

    assert_eq!(
        detect_hardware_tier(&FailingGpu).await,
        Err(RecoveryError::QueryFailed)
    );
    assert_eq!(
        detect_hardware_tier_or_default(&FailingGpu).await,
        HardwareTier::Below8Gb
    );

    // 2) TSPAN OOM backoff halves tile_size (512 -> 256) and retries once to real dry-run completion.
    let root = tempfile::tempdir().unwrap();
    let output_dir = root.path().join("outputs");
    let source_path = make_watermarked_av_source(root.path());
    let (scheduler, _, work_root, _) = make_scheduler(root.path());

    let tile_log = root.path().join("tspan_attempts.log");
    let oom_wrapper = root.path().join("tspan_oom_once.py");
    fs::write(
        &oom_wrapper,
        format!(
            r#"
import importlib.util, json, sys
from pathlib import Path

sys.path.insert(0, {sdk:?})
import hinomo_ipc

session = hinomo_ipc.EngineSession()
spec = session.receive_run()
session.emit("ready")

with Path({log:?}).open("a", encoding="utf-8") as handle:
    handle.write(json.dumps({{"attempt": spec["attempt"], "tile_size": spec["params"].get("tile_size")}}) + "\n")

if spec["attempt"] == 1:
    session.error("OOM", "simulated CUDA OOM at tile_size=512")
    raise SystemExit(1)

loader_spec = importlib.util.spec_from_file_location("tspan_entry", {target:?})
module = importlib.util.module_from_spec(loader_spec)
loader_spec.loader.exec_module(module)
raise SystemExit(module.run(session, module.parse_request(spec)))
"#,
            sdk = repository_path("engines/sdk").to_string_lossy(),
            log = tile_log.to_string_lossy(),
            target = repository_path("engines/upscale-tspan/entrypoint.py").to_string_lossy(),
        ),
    )
    .unwrap();

    // Only specify dry_run_upscale in explicit params so HardwareTier::Gb16 supplies tile_size=512.
    let mut explicit_params = serde_json::Map::new();
    explicit_params.insert("dry_run_upscale".into(), serde_json::json!(true));
    let request = build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: "job-m3a-tspan-oom".into(),
        source_media: SourceMedia::new(&source_path).unwrap(),
        clip_range: Some(ClipRange::new(0, 1000).unwrap()),
        stage_order: StageOrder::new(vec![Stage::Upscaling]).unwrap(),
        stages: vec![VideoStageSpec::custom(
            Stage::Upscaling,
            UPSCALE_TSPAN_ENGINE_ID,
            EngineCommand {
                env: Default::default(),
                program: python(),
                args: vec![oom_wrapper.into_os_string()],
            },
            explicit_params,
        )],
        output_directory: output_dir,
        private_mode: PrivateMode(false),
        hardware_tier: Some(HardwareTier::Gb16),
        priority: 0,
    })
    .unwrap();

    // Verify HardwareTier::Gb16 injected tile_size=512.
    assert_eq!(request.stages[0].params["tile_size"], 512);
    assert_eq!(request.stages[0].backoff.min_tile_size, 64);

    let result = scheduler
        .submit_with_options(
            request,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools: MediaTools::default(),
                }),
                progress: None,
            },
        )
        .wait()
        .await
        .unwrap();

    assert_eq!(result.state, JobState::Completed);
    assert_eq!(result.attempts.len(), 2);
    let backoffs: Vec<_> = result.oom_backoffs().collect();
    assert_eq!(backoffs.len(), 1);
    assert_eq!(backoffs[0].before.tile_size, Some(512));
    assert_eq!(backoffs[0].after.tile_size, Some(256));

    let attempts: Vec<serde_json::Value> = fs::read_to_string(&tile_log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0]["attempt"], 1);
    assert_eq!(attempts[0]["tile_size"], 512);
    assert_eq!(attempts[1]["attempt"], 2);
    assert_eq!(attempts[1]["tile_size"], 256);

    MediaTools::default()
        .verify_artifact(
            &result.outputs[0].path,
            &ArtifactExpectation {
                dimensions: Some((640, 480)),
                video_codec: Some("hevc".into()),
                allowed_video_codecs: None,
                audio_codecs: Some(vec!["aac".into()]),
                duration_ms: Some((1000, 300)),
            },
        )
        .unwrap();
    assert_workspace_clean(&work_root);
}

#[tokio::test]
async fn major_1_scheduler_concurrent_double_resume_allows_only_one_and_preserves_completion() {
    if !dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let output_dir = root.path().join("outputs");
    let source_path = make_watermarked_av_source(root.path());
    let (scheduler, sqlite, work_root, _) = make_scheduler(root.path());

    let stage2_flag = root.path().join("fail_once.flag");
    fs::write(&stage2_flag, b"fail").unwrap();
    let stage2_wrapper = root.path().join("stage2_fail_once.py");
    fs::write(
        &stage2_wrapper,
        format!(
            r#"
import runpy, sys, time
from pathlib import Path
if Path({flag:?}).exists():
    sys.path.insert(0, {sdk:?})
    import hinomo_ipc
    session = hinomo_ipc.EngineSession()
    session.receive_run()
    session.emit("ready")
    session.error("ENGINE_CRASH", "injected stage 2 failure")
    raise SystemExit(1)
time.sleep(0.25)
runpy.run_path({target:?}, run_name="__main__")
"#,
            flag = stage2_flag.to_string_lossy(),
            sdk = repository_path("engines/sdk").to_string_lossy(),
            target =
                repository_path("engines/mosaic-kukkiri-kiyo-v4/entrypoint.py").to_string_lossy(),
        ),
    )
    .unwrap();

    let job_id = "job-m3a-double-resume-race";
    let request = build_video_pipeline_job(VideoPipelineJobSpec {
        job_id: job_id.into(),
        source_media: SourceMedia::new(&source_path).unwrap(),
        clip_range: Some(ClipRange::new(0, 1000).unwrap()),
        stage_order: StageOrder::new(vec![Stage::WatermarkRemoval, Stage::MosaicRestoration])
            .unwrap(),
        stages: vec![
            VideoStageSpec::watermark_lama(
                engine_cmd("engines/watermark-lama/entrypoint.py"),
                WatermarkLamaParams {
                    mask_regions: vec![[0.6, 0.7, 0.25, 0.15]],
                    crop_padding: 16,
                    dry_run_inpaint: true,
                },
            )
            .unwrap(),
            VideoStageSpec::mosaic_kukkiri_kiyo_v4(
                EngineCommand {
                    env: Default::default(),
                    program: python(),
                    args: vec![stage2_wrapper.into_os_string()],
                },
                MosaicKukkiriParams {
                    dry_run_restore: true,
                    ..Default::default()
                },
            )
            .unwrap(),
        ],
        output_directory: output_dir,
        private_mode: PrivateMode(false),
        hardware_tier: Some(HardwareTier::Gb16),
        priority: 0,
    })
    .unwrap();

    let first = scheduler
        .submit_with_options(
            request,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: NvencCodec::Hevc,
                    media_tools: MediaTools::default(),
                }),
                progress: None,
            },
        )
        .wait()
        .await
        .unwrap();
    assert_eq!(first.state, JobState::Failed);

    fs::remove_file(&stage2_flag).unwrap();

    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let mut tasks = Vec::new();
    for _ in 0..2 {
        let sched = scheduler.clone();
        let sync_barrier = barrier.clone();
        tasks.push(tokio::spawn(async move {
            sync_barrier.wait().await;
            sched.resume_job(
                job_id,
                SubmitOptions {
                    final_encode: Some(FinalEncodeConfig {
                        codec: NvencCodec::Hevc,
                        media_tools: MediaTools::default(),
                    }),
                    progress: None,
                },
            )
        }));
    }

    let r1 = tasks.pop().unwrap().await.unwrap();
    let r2 = tasks.pop().unwrap().await.unwrap();
    let (winner, loser) = match (r1, r2) {
        (Ok(handle), Err(err)) | (Err(err), Ok(handle)) => (handle, err),
        (Ok(_), Ok(_)) => panic!("both concurrent resume_job calls succeeded"),
        (Err(e1), Err(e2)) => panic!("both concurrent resume_job calls failed: {e1:?}, {e2:?}"),
    };
    assert!(
        matches!(loser, SchedulerError::JobAlreadyActive),
        "expected JobAlreadyActive, got {loser:?}"
    );
    let result = winner.wait().await.unwrap();
    assert_eq!(result.state, JobState::Completed);
    assert_eq!(result.attempts.len(), 1, "Stage 1 must remain skipped");
    assert_eq!(sqlite.list_jobs().unwrap()[0].state, "completed");
    assert_workspace_clean(&work_root);
}
