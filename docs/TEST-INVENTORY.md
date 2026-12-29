# Hinomo Studio 테스트 인벤토리

v1.2.2 앱 업데이트 알림 작업본(기준 `4e0da88`)의 Windows Rust 테스트는 290건이다. 엄격 모드에서 GPU 없는 필터로 267건, 별도 NVENC 실행으로 22건을 확인한다. 필터 없는 `cargo test --workspace --locked`는 두 계층을 함께 실행하고 실모델 1건을 무시한다.

| 대상 | GPU 없는 CI 필수 | NVENC 하드웨어 | 실 CUDA 모델 | 합계 |
| --- | ---: | ---: | ---: | ---: |
| `crates/core` | 26 | 0 | 0 | 26 |
| `crates/media` | 16 | 3 | 0 | 19 |
| `crates/runtime` | 174 | 8 | 0 | 182 |
| `apps/desktop/src-tauri` | 51 | 11 | 1 | 63 |
| 합계 | 267 | 22 | 1 | 290 |

## CI 실행 계약

1. [verify-core](../.github/workflows/ci.yml)는 `windows-latest`에서 `HINOMO_STRICT_TESTS=1`로 실행한다. Rust 외에 [npm test](../apps/desktop/package.json) 45건(TypeScript 40, MJS 5), Python SDK 32건, mock 독립 실행 8개 시나리오, 라이선스 목록과 합성 자료 생성을 검사한다. Rust에는 M1 24건, 수명주기 회귀 4건, IPC 계약 8건, 엔진 스모크 10개 파일 58건, 미디어 단위·계약·통합 16건이 포함된다.
2. [GPU 하네스](../scripts/run-gpu-verification.ps1)의 `-ListNvencTests`가 반환하는 전체 이름만 `--exact --skip`으로 제외한다. CI 요약의 `Deferred (NVENC hardware required)`에 각 이름을 표시한다. `verify-real-gpu`는 같은 목록을 `-RunNvencSuite`로 실행한다. 모델 대역을 쓰더라도 최종 인코딩과 일부 중간 체크포인트는 실제 NVENC를 사용한다.
3. `workflow_dispatch`에서 `run_gpu_e2e=true`를 선택하면 위 하드웨어 검사에 이어 `-RunRealLama`가 유일한 `#[ignore]` 테스트를 실행한다. [GPU 검증 절차](GPU-VERIFICATION.md)에 따라 두 보고서를 구분한다.

### NVENC 전용 22건의 위치

| 대상 | 건수 | 목록에서 식별하는 범위 |
| --- | ---: | --- |
| 데스크톱 `lib.rs` | 1 | 비동기 런타임 외부 스레드의 M1 제출·취소·완료 |
| 데스크톱 `runtime.rs` | 9 | 진행 이벤트, 다단계 순서, 재개 2건, 하드웨어 기본값, 재시작 코덱, 작업 순서, M3b 자막 병합, M4 제출 |
| `ipc_contract_characterization` | 1 | 프라이빗 완료·취소 원본. 별도 Windows 소프트웨어 HEVC 검사도 같은 단언을 실행한다. |
| `ffmpeg_roundtrip` | 3 | 오디오 패킷, 구간 추출, 소프트 자막 병합 모두 최종 HEVC 인코딩 포함 |
| `m2_pipeline_integration` | 1 | FFV1에서 최종 영상으로 변환. 미리보기 2건은 CI 필수 |
| `m3a_multistage_integration` | 5 | 전체 |
| `m3b_subtitle_translation_integration` | 1 | 병렬 번역·이중 SRT·소프트 자막 병합. 나머지 5건은 CI 필수 |
| `m4_diffusion_integration` | 1 | 다단계 재개·큐. 자원 한도와 재시도 2건은 CI 필수 |

### 의존성과 누락 감지

- Python 3.12에 `av`, `opencv-python-headless`, `numpy`, `pillow`(`PIL`)를 설치하고 `HINOMO_PYTHON`을 해당 실행 파일로 설정한다. PATH에 Python, FFmpeg, FFprobe가 필요하다. CI에서 실행 파일과 import를 확인한다. 데스크톱의 FFmpeg·LaMa 의존성 검사와 생성 영상 검사는 `HINOMO_STRICT_TESTS`가 `1` 또는 대소문자를 구분하지 않는 `true`일 때 누락된 의존성을 실패로 처리한다. 모델 누락 검사용 `kukkiri`는 없어야 하고 `HINOMO_PROPAINTERX_DIR`은 설정하지 않는다.
- [공통 의존성 검사](../crates/runtime/tests/video_dependencies/mod.rs)로 M2·M3a·M4 9건과 영상 스모크 30건을 보호한다. [왕복 검사](../crates/media/tests/ffmpeg_roundtrip.rs) 3건과 [생성 영상 검사](../crates/media/tests/artifact_verification.rs) 8건도 엄격 모드에서는 도구 누락 시 실패한다. CI는 `cargo test --workspace --locked -- --list`의 전체 목록에 실 LaMa가 정확히 1건 있는지 확인하고 NVENC와 실 LaMa를 제외한 이름과 실행 수를 대조한다. 전체 건수는 통과·실패·무시·이관 건수의 합과 일치해야 한다. NVENC 하네스도 목록에 있는 대상과 실제 통과 이름, 집계 수, 필터 수를 대조한다. 누락, 건너뛰기 메시지 또는 Cargo 오류가 있으면 실패한다.
- [original_archives](../crates/runtime/src/installer.rs#L1662)는 `HINOMO_TEST_ARCHIVES`가 없으면 본문을 실행하지 않는다. CI에서 [고정 버전 소스](../crates/runtime/src/installer/sources.rs)의 ZIP 2개(`<revision>.zip`)와 [가중치 목록](../engines/sdk/upscale_weights.json)의 ProPainter 파일 3개를 임시 폴더에 받아 이 변수를 지정한다. 로컬 재현에도 동일한 원본 자료가 필요하다. 이 검사는 설치 자료의 무결성을 확인하며 모델 추론을 실행하지 않는다.
- [생성기](../scripts/generate-test-fixtures.py)는 기본 영상 10개와 `manifest.json`을 만든다. 4K와 장시간 영상은 선택 사항이다. 선택된 영상이나 `manifest.json`이 이미 있으면 파일을 쓰기 전에 충돌 목록을 출력하고 종료한다. 해당 파일들을 교체할 때만 `--force`를 지정한다. `artifact_verification`은 그중 8종을 별도로 생성해 [verify.rs](../crates/media/src/verify.rs)의 디코딩, 스트림, 동기화, 검은 화면, 자막 및 도구 오류 처리를 확인한다. 추가 6건은 FFmpeg로 짧은 검정 영상, 저프레임률, 단속적 검정, 공백으로 나뉜 SRT, MP4 내장 자막, A/V 종료 시각 편차를 검사한다. 이 6건은 Python 없이 실행할 수 있다. 생성기를 호출하는 2건은 `HINOMO_PYTHON`을 우선 사용하며, 그중 1건은 충돌 시 기존 영상과 manifest의 SHA-256 보존과 강제 재생성을 확인한다.
- 로컬에서 CI와 같은 필터를 실행하려면 저장소 루트에서 다음 명령을 사용한다.

```powershell
$env:HINOMO_STRICT_TESTS = '1'
$nvenc = @(& ./scripts/run-gpu-verification.ps1 -ListNvencTests)
$skip = foreach ($name in $nvenc) { '--skip'; $name }
cargo test --workspace --locked -- --exact --show-output @skip
```

## 모델 실행 범위

| 경로 | 실행 내용 |
| --- | --- |
| `mock_engine.py` | M1의 프로세스·IPC·재시도·취소, M2의 활성 작업 대기, M4의 메모리 한계와 재시도 정책에 사용한다. 독립 실행은 `success`, `noise_and_flood`, `oom_once`, `crash`, `stale_attempt`, `bad_artifact`, `slow_stage`, 협력 취소를 확인한다. `hang_cancel`은 Rust에서 검사한다. |
| `dry_run_inpaint`, `dry_run_restore`, `dry_run_upscale`, `dry_run_stt` | Python 어댑터에서 합성 입력과 대체 결과로 영상·자막·진행률·취소·재개를 검증한다. M2는 LaMa, M3a는 LaMa·Kukkiri·TSPAN, M3b는 Kotoba와 번역 대역, M4는 DiffuEraser·Kukkiri LTX·SeedVR2를 사용한다. |
| SDK unittest | 탐지 데이터는 `dry_run`과 대역을 사용한다. 다운로드는 가짜 응답을 쓰고 ProPainterX 합성은 `run_cli`를 대체한 뒤 OpenCV로 검사한다. `dry_run=false`인 모델 누락·오프라인 검사도 오류 경로에서 끝난다. |
| 실 GPU E2E | [m2_wave3_real_lama_cuda_vertical_e2e](../apps/desktop/src-tauri/tests/m2_e2e_real_lama.rs#L117)는 유일한 `#[ignore]`다. RTX, CUDA, 네트워크, 실제 LaMa 설치·가중치·추론을 요구한다. `workflow_dispatch`에서 `run_gpu_e2e=true`인 경우에만 GPU 러너에서 실행한다. |

## 테스트별 분류

단위는 개별 계산·파싱·상태 전이, 계약은 형식·정책·호출 경계 검증이다. 통합은 외부 프로세스, 파일, 데이터베이스 또는 여러 구성 요소를 함께 실행한다. 같은 파일에서 계층이 다른 경우 행을 나눴다.

### `apps/desktop/src-tauri/src/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [lib.rs](../apps/desktop/src-tauri/src/lib.rs#L648) | 통합 | 1 | `m1_submit_job_runs_cancels_and_completes_from_non_tokio_thread` |
| [operations.rs](../apps/desktop/src-tauri/src/operations.rs#L321) | 단위 | 4 | `completion_and_cancellation_commit_once`, `list_active_restores_running_and_cancelling_snapshots`, `preview_reserves_all_engines_and_gpu`, `revisions_advance_and_cancellation_rejects_late_progress` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L5086) | 통합 | 1 | `cancel_during_first_preview_frame_stops_further_extractions` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L3233) | 단위 | 5 | `data_override_wins_over_portable_file`, `portable_file_selects_data_beside_exe`, `missing_or_directory_marker_uses_default_data_dir`, `finds_engines_beside_exe`, `detect_hardware_tier_returns_presets_and_safe_fallback` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L7295) | 단위 | 1 | `m4_detect_hardware_tier_returns_all_nine_video_engine_presets` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L3294) | 계약 | 5 | `lists_thirteen_engines_and_registers_byob_sdk`, `private_startup_removes_unverifiable_prepared_and_changed_sources`, `private_rejects_missing_codec_and_blocks_unfinished_compound_parts`, `private_recovery_is_anonymous_owned_exclusive_and_discardable`, `private_approval_is_origin_bound_and_consumed_once` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L4637) | 계약 | 5 | `power_checks_current_queue_success_and_global_activity`, `countdown_delivery_failure_releases_reservation_without_executing`, `power_guard_and_countdown_events`, `propainter_auto_requires_targets_or_manual_mask`, `audit_major_ocr_requires_explicit_text_targets` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L4864) | 계약 | 5 | `audit_major_preview_and_job_share_tier_params`, `saved_models_apply_to_preview_and_job_without_changing_the_command`, `new_stage_params_and_checkpoint_defaults`, `m3b_translation_profile_and_keyring_secret_isolation_crud`, `m3b_term_dictionary_crud` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L6946) | 계약 | 2 | `m3b_major2_and_minor1_cow_keyring_swap_rollback_and_origin_guard`, `m4_build_stage_specs_validates_diffusion_engines_and_4n_plus_1_batch_size` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L3345) | 통합 | 5 | `probe_and_frame_extraction_return_png_data_url_without_disk_cache`, `major_1_cancel_job_terminates_engine_and_reports_cancelled_with_zero_outputs`, `major_3_progress_events_drain_before_terminal_state_and_never_revert`, `portable_engine_uses_same_tspan_weights_as_app`, `private_startup_uses_managed_tools_despite_broken_path_ffprobe` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L3900) | 통합 | 5 | `private_startup_preserves_video_when_path_probes_disagree`, `private_startup_without_ffprobe_preserves_merged_video`, `private_new_job_keeps_original_metadata_on_encoder_failure`, `private_compound_retry_preserves_contract_and_uses_original_folder`, `private_resume_forwards_checkpoint_and_cleans_after_publication` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L4408) | 통합 | 5 | `private_missing_audio_retains_restored_video_for_encode_only_retry`, `preview_and_supervisor_use_updated_tools_without_path`, `preview_applies_clip_once_and_runs_both_stages`, `multistage_submit_job_runs_default_and_custom_stage_orders`, `resume_job_skips_completed_stage_one_and_drains_progress` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L5473) | 통합 | 5 | `resume_reuses_nvenc_checkpoint`, `major_1_app_runtime_concurrent_double_resume_prevents_state_corruption_and_keeps_cancel_working`, `minor_1_hardware_tier_presets_apply_when_stage_params_omitted`, `minor_2_restart_resume_preserves_original_nvenc_codec`, `minor_4_list_jobs_preserves_deterministic_newest_first_order` |
| [runtime.rs](../apps/desktop/src-tauri/src/runtime.rs#L6602) | 통합 | 4 | `m3b_submit_job_video_stt_dual_translation_soft_mux_and_untranslated_warning`, `m3b_submit_job_private_mode_blocks_remote_without_approval`, `m3b_major1_app_runtime_resume_rejects_video_plus_subtitle_job_and_preserves_checkpoint`, `m4_submit_job_dry_run_e2e_diffueraser_ltx_seedvr2` |

### `apps/desktop/src-tauri/tests/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [ipc_contract_characterization.rs](../apps/desktop/src-tauri/tests/ipc_contract_characterization.rs#L68) | 계약 | 4 | `submit_and_preview_accept_desktop_payloads`, `legacy_install_upgrades_to_v2_and_survives_failed_source_refresh`, `recovery_lists_only_anonymous_progress_and_discards_only_the_session`, `private_ipc_contract_with_software_hevc` |
| [ipc_contract_characterization.rs](../apps/desktop/src-tauri/tests/ipc_contract_characterization.rs#L291) | NVENC | 1 | `private_completion_and_cancellation_keep_summary_events_and_storage_anonymous` |
| [ipc_contract_characterization.rs](../apps/desktop/src-tauri/tests/ipc_contract_characterization.rs#L426) | 통합 | 4 | `preview_forwards_download_and_cancels_the_entire_tree`, `active_install_blocks_clear_and_cancels_before_provisioning`, `clear_removes_only_managed_weights_and_reports_bytes`, `open_folder_rejects_unknown_missing_and_injected_targets` |
| [m2_e2e_real_lama.rs](../apps/desktop/src-tauri/tests/m2_e2e_real_lama.rs#L118) | 실 GPU E2E | 1 | `m2_wave3_real_lama_cuda_vertical_e2e` |

### `apps/desktop/src/lib/__tests__/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [appUpdate.test.ts](../apps/desktop/src/lib/__tests__/appUpdate.test.ts#L7) | 단위 | 5 | `Only an available app release shows the banner`, `App version labels preserve a single prefix and empty versions`, `Browser preview keeps app update actions local`, `Private manual results stay session-only after returning to normal mode`, `Current version survives an interrupted initial update check` |
| [engineNavigation.test.ts](../apps/desktop/src/lib/__tests__/engineNavigation.test.ts#L9) | 단위 | 5 | `navigation preserves the last category without reopening an install dialog`, `context opens the selected engine category or translation profiles`, `installation prompts select only missing active engines and omit STT for previews`, `trial video stages skip the model download prompt`, `all three languages provide the install prompt and actions` |
| [operationState.test.ts](../apps/desktop/src/lib/__tests__/operationState.test.ts#L13) | 단위 | 4 | `late snapshots preserve newer events and restore independent operations`, `terminal operations cannot be revived by a delayed snapshot or event`, `equal revisions cannot undo cancellation`, `metrics distinguish unknown, zero and estimates` |
| [privateRecovery.test.ts](../apps/desktop/src/lib/__tests__/privateRecovery.test.ts#L15) | 단위 | 1 | `Recovery details expose only progress, size and model` |
| [privateRecovery.test.ts](../apps/desktop/src/lib/__tests__/privateRecovery.test.ts#L22) | 계약 | 2 | `Browser recovery has no sessions and does not echo the output folder`, `Recovery IPC never sends a hidden destination when sameAsSource is enabled` |
| [utilities.test.ts](../apps/desktop/src/lib/__tests__/utilities.test.ts#L39) | 단위 | 5 | `Timecode round trip, bounds and invalid input`, `Same-as-source handles drive roots and nested paths`, `Hardware matrix uses total VRAM, RAM, goal and detection`, `interrupted is inactive and standalone resume starts queue tracking`, `unknown duration and out-of-bounds clips cannot silently truncate` |
| [utilities.test.ts](../apps/desktop/src/lib/__tests__/utilities.test.ts#L290) | 단위 | 2 | `Optional SDK counts stay separate, including when registered`, `Changing source ownership preserves the independently chosen model folder` |
| [utilities.test.ts](../apps/desktop/src/lib/__tests__/utilities.test.ts#L28) | 계약 | 5 | `All languages cover every message`, `private recovery policy names both actions in every locale`, `private approval is limited to one selected file`, `approval is bound to the normalized profile origin`, `auto and florence2 require a target or prompt without a manual mask` |
| [utilities.test.ts](../apps/desktop/src/lib/__tests__/utilities.test.ts#L201) | 계약 | 5 | `OCR rejects empty targets and omits stale visual prompts`, `ProPainterX applies hardware recommendations including crop padding`, `Engine setup and update notices distinguish optional and unverified features`, `Private mode is synchronized by the app even when engine settings are unmounted`, `Install dialog and cards show the effective source and lock environment overrides` |
| [utilities.test.ts](../apps/desktop/src/lib/__tests__/utilities.test.ts#L53) | 통합 | 5 | `Preferences survive reload and reject corrupt storage`, `private output edits and picker results never reach saved preferences`, `queue power requires a live subscription and displays a cancellable reservation without a tick`, `a late power response cannot revive an already cancelled countdown`, `SeedVR2 installation stays locked until the saved paths reach the catalog` |
| [utilities.test.ts](../apps/desktop/src/lib/__tests__/utilities.test.ts#L379) | 통합 | 1 | `A failed catalog refresh keeps installation blocked until a successful retry` |

### `apps/desktop/tests/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [jobState.test.mjs](../apps/desktop/tests/jobState.test.mjs#L52) | 단위 | 5 | `terminal event arriving before submit_job invoke resolve is never reverted to running`, `fast failure arriving before resume_job invoke resolve stays failed and resumable`, `advanced running progress arriving before invoke resolve is not rewound to queued`, `higher run_generation from explicit resume cleanly transitions failed -> running`, `untranslated_count is preserved when terminal event arrives before late invoke summary` |

### `crates/core/src/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [domain.rs](../crates/core/src/domain.rs#L696) | 단위 | 5 | `default_stage_order_and_user_reordering`, `hardware_tier_uses_available_memory`, `oom_retries_once_and_preserves_seedvr2_batch_constraint`, `oom_cannot_retry_without_a_real_reduction`, `mask_regions_cannot_overflow` |
| [domain.rs](../crates/core/src/domain.rs#L811) | 단위 | 3 | `hardware_tier_recommended_params_cover_v1_engines`, `diffusion_oom_backoff_policies_reduce_and_stop_at_floor`, `tspan_oom_backoff_halves_tile_size_with_minimum_floor` |
| [domain.rs](../crates/core/src/domain.rs#L713) | 계약 | 2 | `clip_and_preview_ranges_are_validated_even_when_deserialized`, `checkpoint_modes_round_trip` |
| [ipc.rs](../crates/core/src/ipc.rs#L211) | 계약 | 4 | `command_and_event_use_flat_v1_envelopes`, `invalid_version_sequence_and_progress_are_rejected`, `stale_attempt_and_duplicate_sequence_do_not_advance_filter`, `completion_requires_all_three_gates` |
| [job.rs](../crates/core/src/job.rs#L154) | 단위 | 3 | `completion_waits_for_video_subtitles_and_every_local_fallback`, `video_only_job_does_not_wait_for_disabled_subtitles`, `terminal_jobs_cannot_complete_from_late_branch_events` |
| [translation.rs](../crates/core/src/translation.rs#L392) | 단위 | 4 | `overlapping_context_is_not_part_of_the_unique_translation_lines`, `dictionary_preserves_terms_and_escapes_newlines`, `classifier_distinguishes_valid_refusal_empty_malformed_and_suspicious_outputs`, `dual_subtitle_combines_lines_and_deduplicates_identical_text` |
| [translation.rs](../crates/core/src/translation.rs#L453) | 계약 | 5 | `remote_failure_falls_back_locally_and_double_failure_keeps_original`, `private_mode_blocks_remote_unless_session_is_explicitly_approved`, `srt_format_and_parse_roundtrip_with_boundaries_and_multiline_text`, `srt_parser_rejects_invalid_timecodes_and_ranges`, `stt_track_json_parser_validates_flat_engine_schema` |

### `crates/media/src/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [lib.rs](../crates/media/src/lib.rs#L843) | 단위 | 1 | `ffprobe_parser_preserves_fractional_fps_and_audio` |
| [lib.rs](../crates/media/src/lib.rs#L859) | 계약 | 5 | `clip_checkpoint_and_preview_use_lossless_encoding_without_overwriting`, `final_encode_uses_the_selected_nvenc_codec_and_audio_passthrough`, `final_encode_with_audio_and_frame_extract_commands_protect_sources`, `discovery_rejects_wrong_empty_and_hanging_versions`, `discovery_rejects_versionless_for_both_tools` |
| [lib.rs](../crates/media/src/lib.rs#L1162) | 계약 | 1 | `pair_in_dir_and_bin_dir_detect_local_tools` |
| [lib.rs](../crates/media/src/lib.rs#L1126) | 통합 | 1 | `discovery_skips_broken_path_and_bundled_pairs` |

### `crates/media/tests/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [artifact_verification.rs](../crates/media/tests/artifact_verification.rs#L129) | 통합 | 3 | `short_black_clip_counts_all_frames`, `low_fps_black_clip_includes_last_frame`, `intermittent_black_frames_accumulate_across_short_runs` |
| [artifact_verification.rs](../crates/media/tests/artifact_verification.rs#L150) | 통합 | 3 | `whitespace_separates_srt_cues_without_rejecting_overlap`, `mp4_with_mov_text_verifies_embedded_subtitles`, `av_end_drift_can_exceed_limit_with_valid_start_and_duration` |
| [artifact_verification.rs](../crates/media/tests/artifact_verification.rs#L245) | 통합 | 1 | `fixture_generator_preserves_existing_files_unless_forced` |
| [artifact_verification.rs](../crates/media/tests/artifact_verification.rs#L293) | 통합 | 1 | `deep_verification_of_generated_media` |
| [ffmpeg_roundtrip.rs](../crates/media/tests/ffmpeg_roundtrip.rs#L71) | 통합 | 3 | `ffv1_checkpoint_and_nvenc_output_preserve_the_audio_packets`, `probe_frame_extraction_and_clip_range_audio_mux_work_end_to_end`, `soft_mux_srt_into_mp4_and_mkv_preserves_audio_and_subtitle_streams` |

### `crates/runtime/src/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [catalog.rs](../crates/runtime/src/catalog.rs#L171) | 계약 | 4 | `builtin_catalog_contains_all_thirteen_v1_engines`, `rejects_duplicate_invalid_and_incomplete_entries`, `rejects_blank_engine_id_before_gpu_execution`, `gpu_requirement_validates_resource_kind_and_positive_minimum` |
| [ffmpeg.rs](../crates/runtime/src/ffmpeg.rs#L491) | 단위 | 1 | `parses_btbn_checksums_manifest` |
| [ffmpeg.rs](../crates/runtime/src/ffmpeg.rs#L504) | 계약 | 4 | `invalid_staged_pair_preserves_existing_files`, `failed_second_move_restores_both_files`, `rejects_linked_install_directory`, `detect_status_handles_missing_custom_tools` |
| [installer.rs](../crates/runtime/src/installer.rs#L2082) | 단위 | 1 | `checksum_parsing_and_hashing` |
| [installer.rs](../crates/runtime/src/installer.rs#L1320) | 계약 | 5 | `rejects_unaccepted_license_and_invalid_ids_before_any_side_effect`, `byob_engines_register_a_sdk_folder_instead_of_installing_python`, `uninstall_refuses_links_and_leaves_their_targets_intact`, `minor_1_linked_envs_root_refuses_lock_file_creation`, `audit_major_tspan_rejects_corrupt_default_and_checks_valid_digest` |
| [installer.rs](../crates/runtime/src/installer.rs#L1625) | 계약 | 5 | `flash_weights_require_complete_verified_set`, `overlap_rejected_on_save_and_launch`, `diffueraser_ready_only_for_safetensors_without_code`, `legacy_source_matches_install_view_and_can_return_to_default`, `seed_sources_share_a_root_but_not_custom_models` |
| [installer.rs](../crates/runtime/src/installer.rs#L1967) | 계약 | 5 | `source_junction_is_rejected`, `propainter_checkout_requires_all_three_weights`, `ensure_uv_prefers_path_then_downloads_once_and_cleans_failed_downloads`, `uv_asset_names_cover_supported_platforms_only`, `kukkiri_cuda_runtime_dll_copies_and_verifies_sha256` |
| [installer.rs](../crates/runtime/src/installer.rs#L2126) | 계약 | 2 | `kukkiri_cuda_runtime_dll_skips_without_pynvvideocodec_and_errors_without_source`, `kukkiri_cuda_runtime_dll_rejects_links_and_path_escape` |
| [installer.rs](../crates/runtime/src/installer.rs#L1403) | 통합 | 5 | `install_status_resolve_and_uninstall_with_mock_uv`, `install_without_lock_file_uses_pyproject_and_pytorch_index`, `failed_install_rolls_back_and_a_stale_partial_directory_is_replaced`, `original_archives`, `legacy_venv_and_external_checkout_survive_source_setup` |
| [installer.rs](../crates/runtime/src/installer.rs#L2003) | 통합 | 3 | `resolve_requires_an_entrypoint_in_catalog_and_on_disk`, `kukkiri_install_runs_windows_cuda_dll_post_install_hook`, `install_parses_hinomo_extra_indexes_and_runs_two_step_no_deps_pip_install` |

### `crates/runtime/src/installer/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [progress.rs](../crates/runtime/src/installer/progress.rs#L411) | 통합 | 1 | `cancellation_joins_source_worker_before_retry` |
| [progress.rs](../crates/runtime/src/installer/progress.rs#L450) | 단위 | 2 | `file_progress_uses_only_reported_sizes`, `simple_progress_is_wire_compatible` |
| [progress.rs](../crates/runtime/src/installer/progress.rs#L499) | 통합 | 1 | `cancel_silent_uv_tree_and_retry_with_cache` |
| [weights.rs](../crates/runtime/src/installer/weights.rs#L883) | 계약 | 3 | `manifest_cleanup_preserves_unrelated_files_and_counts_only_removed_bytes`, `manual_diffueraser_is_never_deletable`, `unrelated_and_incomplete_snapshots_cannot_prove_readiness` |
| [weights.rs](../crates/runtime/src/installer/weights.rs#L842) | 계약 | 3 | `custom_model_is_readable_but_never_managed`, `folder_requires_catalog_and_real_directory`, `hf_discovery_ownership_and_deletion` |
| [sources.rs](../crates/runtime/src/installer/sources.rs#L687) | 계약 | 2 | `pinned_sources_and_zip_slip`, `path_priority_and_portability` |

### `crates/runtime/src/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [lib.rs](../crates/runtime/src/lib.rs#L15) | 통합 | 1 | `background_children_have_no_console_window` |
| [pipeline.rs](../crates/runtime/src/pipeline.rs#L1337) | 단위 | 1 | `minor_2_mask_regions_enforce_normalized_fit_bounds` |
| [power.rs](../crates/runtime/src/power.rs#L164) | 단위 | 2 | `countdown_executes_once_at_zero`, `cancellation_including_zero_prevents_execution` |
| [power.rs](../crates/runtime/src/power.rs#L133) | 계약 | 2 | `sleep_uses_native_boolean_abi_and_reports_os_error`, `platform_commands` |
| [privacy.rs](../crates/runtime/src/privacy.rs#L863) | 통합 | 5 | `recovery_sharing_violation_preserves_video_until_probe_succeeds`, `recovery_audio_only_is_confirmed_invalid`, `coexistence_standalone_empty_job`, `coexistence_standalone_corrupt_job`, `coexistence_standalone_missing_parts` |
| [privacy.rs](../crates/runtime/src/privacy.rs#L967) | 통합 | 4 | `coexistence_missing_final_empty_job`, `coexistence_missing_final_corrupt_job`, `coexistence_missing_final_missing_parts`, `recovery_missing_final_keeps_lower_stage_blocked` |
| [scheduler.rs](../crates/runtime/src/scheduler.rs#L2618) | 계약 | 5 | `private_subtitle_names_do_not_identify_the_source`, `final_major_02_forced_wait_io_error_blocks_gpu`, `major_m3_resume_does_not_release_unconfirmed_engine_tree`, `major_2_preview_sample_rejected_when_gpu_gate_blocked`, `major_2_preview_tree_termination_blocks_scheduler_gpu_gate` |
| [scheduler.rs](../crates/runtime/src/scheduler.rs#L2784) | 계약 | 1 | `progress_forwarder_continues_after_broadcast_lag` |
| [supervisor.rs](../crates/runtime/src/supervisor.rs#L994) | 계약 | 1 | `private_progress_only_exposes_known_stage_labels` |
| [translate.rs](../crates/runtime/src/translate.rs#L340) | 계약 | 1 | `major_m6_transport_rejects_insecure_remote_before_credentials` |
| [updates.rs](../crates/runtime/src/updates.rs#L668) | 계약 | 6 | `app_semver_order_and_safe_release_urls`, `app_release_filters_and_summary`, `app_ttl_etag_offline_and_dismissal`, `app_private_checks_never_persist`, `app_cache_reads_legacy_engine_state`, `app_pending_dismiss_cannot_persist_across_private_transition` |
| [updates.rs](../crates/runtime/src/updates.rs#L912) | 계약 | 3 | `private_transition_after_sync_prevents_cache_persist`, `private_transition_cancels_before_second_repository`, `privacy_ttl_etag_dismiss_and_failure` |

### `crates/runtime/tests/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [m1_integration.rs](../crates/runtime/tests/m1_integration.rs#L104) | 통합 | 5 | `m1_noise_and_flood`, `final_minor_02_blank_engine_id_rejected_before_spawn`, `m1_hang_cancel_kills_child_and_grandchild`, `m1_crash_and_bad_artifact_reject_completion`, `m1_stale_attempt_is_discarded` |
| [m1_integration.rs](../crates/runtime/tests/m1_integration.rs#L464) | 통합 | 5 | `m1_oom_backoff_failure_and_next_job`, `m1_private_mode_and_translation_fallback`, `m2_other_job_final_output_under_old_workspace_survives_root_change`, `m2_unfinished_job_output_directory_under_old_workspace_blocks_cleanup`, `m2_source_media_under_old_workspace_blocks_cleanup` |
| [m1_integration.rs](../crates/runtime/tests/m1_integration.rs#L938) | 통합 | 5 | `final_major_01_locked_normal_checkpoint_preserves_completion_and_recovers`, `final_major_01_cleanup_migration_and_workspace_ownership`, `final_major_01_locked_private_checkpoint_is_cleaned_after_restart`, `m1_parallel_translation_barrier_and_fallback_fairness`, `m1_vram_recovery_is_bounded` |
| [m1_integration.rs](../crates/runtime/tests/m1_integration.rs#L1630) | 통합 | 5 | `major_m1_private_cleanup_cannot_delete_general_checkpoints`, `major_m2_replaced_source_cannot_resume_old_checkpoint`, `major_m3_local_timeout_resume_recovers_gpu`, `final_major_m1_managed_roots_reject_source_and_output_collisions`, `final_major_m2_video_branch_finishes_before_local_timeout` |
| [m1_integration.rs](../crates/runtime/tests/m1_integration.rs#L2157) | 통합 | 4 | `final_major_m3_catalog_gpu_minimum_cannot_be_bypassed`, `major_m4_completed_last_stage_does_not_require_next_gpu_query`, `major_m5_missing_oom_params_not_retried_without_reduction`, `major_m6_remote_requires_https_and_length_not_accepted` |
| [m2_pipeline_integration.rs](../crates/runtime/tests/m2_pipeline_integration.rs#L129) | 통합 | 3 | `lama_ffv1_to_nvenc_with_clip_range_audio_and_private_mode`, `preview_sample_generates_before_after_pngs_and_cleans_private_workspace`, `major_2_preview_sample_serializes_behind_active_gpu_job` |
| [m3a_multistage_integration.rs](../crates/runtime/tests/m3a_multistage_integration.rs#L191) | 통합 | 5 | `default_three_stage_pipeline_with_clip_range_audio_and_cleanup`, `custom_stage_order_executes_in_specified_order`, `interrupted_stage_two_resumes_without_reexecuting_stage_one`, `hardware_tier_detection_presets_and_tspan_oom_tile_backoff`, `major_1_scheduler_concurrent_double_resume_allows_only_one_and_preserves_completion` |
| [m3b_subtitle_translation_integration.rs](../crates/runtime/tests/m3b_subtitle_translation_integration.rs#L246) | 통합 | 5 | `m3b_parallel_remote_local_fallback_dual_srt_and_soft_mux`, `m3b_double_failure_keeps_original_and_reports_untranslated_warning`, `m3b_private_mode_blocks_unapproved_remote_and_cleans_workspace`, `m3b_persistence_crud_for_term_dictionary_and_translation_profile`, `characterization_current_behavior_video_plus_subtitle_resume_preserves_checkpoint` |
| [m3b_subtitle_translation_integration.rs](../crates/runtime/tests/m3b_subtitle_translation_integration.rs#L930) | 통합 | 1 | `m3b_minor3_minor4_unique_srt_filenames_and_source_lang_on_total_failure` |
| [m4_diffusion_integration.rs](../crates/runtime/tests/m4_diffusion_integration.rs#L188) | 계약 | 2 | `oom_backoff_relaxes_all_three_diffusion_engines_and_blocks_floor_retry`, `vram_recovery_guards_enforce_catalog_minimums_for_diffusion_engines` |
| [m4_diffusion_integration.rs](../crates/runtime/tests/m4_diffusion_integration.rs#L471) | 통합 | 1 | `diffusion_three_stage_chaining_checkpoint_resume_and_queue_stability` |
| [mosaic_kukkiri_ltx_smoke.rs](../crates/runtime/tests/mosaic_kukkiri_ltx_smoke.rs#L400) | 계약 | 1 | `catalog_defaults_match_kukkiri_ltx_engine` |
| [mosaic_kukkiri_ltx_smoke.rs](../crates/runtime/tests/mosaic_kukkiri_ltx_smoke.rs#L164) | 통합 | 5 | `invalid_payloads_are_rejected_with_invalid_input`, `dry_run_restore_executes_three_staged_passes_for_ffv1_and_mp4`, `dry_run_restore_honours_clip_range_and_single_mode`, `cancel_stops_staged_restore_and_removes_partial_output`, `non_dry_run_without_kukkiri_reports_model_missing` |
| [mosaic_kukkiri_ltx_smoke.rs](../crates/runtime/tests/mosaic_kukkiri_ltx_smoke.rs#L422) | 통합 | 2 | `ltx_skip_check_is_parsed_and_skipped_output_reports_invalid_input`, `ltx_ffv1_mkv_triggers_nvdec_transcode_and_prepares_h264_mp4` |
| [mosaic_kukkiri_smoke.rs](../crates/runtime/tests/mosaic_kukkiri_smoke.rs#L355) | 계약 | 1 | `catalog_defaults_match_kukkiri_engine` |
| [mosaic_kukkiri_smoke.rs](../crates/runtime/tests/mosaic_kukkiri_smoke.rs#L158) | 통합 | 5 | `invalid_payloads_are_rejected_with_invalid_input`, `dry_run_restore_writes_lossless_and_h264_outputs_with_progress`, `dry_run_restore_honours_clip_range`, `cancel_stops_the_frame_loop_and_removes_the_partial_output`, `non_dry_run_without_kukkiri_reports_model_missing` |
| [mosaic_kukkiri_smoke.rs](../crates/runtime/tests/mosaic_kukkiri_smoke.rs#L373) | 통합 | 2 | `skip_check_is_parsed_and_skipped_output_reports_invalid_input`, `ffv1_mkv_triggers_nvdec_transcode_and_prepares_h264_mp4` |
| [stt_kotoba_smoke.rs](../crates/runtime/tests/stt_kotoba_smoke.rs#L358) | 계약 | 1 | `catalog_defaults_match_kotoba_whisper_contract` |
| [stt_kotoba_smoke.rs](../crates/runtime/tests/stt_kotoba_smoke.rs#L141) | 통합 | 5 | `invalid_payloads_are_rejected_with_invalid_input`, `dry_run_outputs_subtitle_track_json_with_progress`, `dry_run_honours_clip_range`, `cancel_stops_dry_run_and_removes_partial_output`, `non_dry_run_reports_model_missing_or_unsupported_when_uninstalled` |
| [stt_whisperx_smoke.rs](../crates/runtime/tests/stt_whisperx_smoke.rs#L354) | 계약 | 1 | `catalog_defaults_match_whisperx_contract` |
| [stt_whisperx_smoke.rs](../crates/runtime/tests/stt_whisperx_smoke.rs#L141) | 통합 | 5 | `invalid_payloads_including_bad_vad_method_are_rejected`, `dry_run_outputs_subtitle_track_json_with_silero_vad_and_progress`, `dry_run_honours_clip_range`, `cancel_stops_dry_run_and_removes_partial_output`, `non_dry_run_reports_model_missing_or_unsupported_when_uninstalled` |
| [upscale_flashvsr_smoke.rs](../crates/runtime/tests/upscale_flashvsr_smoke.rs#L86) | 통합 | 2 | `dry_run_emits_progress_and_result_with_decodable_video`, `invalid_options_and_offline_missing_models_fail_before_native_imports` |
| [upscale_seedvr2_smoke.rs](../crates/runtime/tests/upscale_seedvr2_smoke.rs#L471) | 계약 | 1 | `catalog_defaults_match_seedvr2_3b_and_7b_engines` |
| [upscale_seedvr2_smoke.rs](../crates/runtime/tests/upscale_seedvr2_smoke.rs#L173) | 통합 | 5 | `rejects_non_4n_plus_1_batch_size_and_invalid_params`, `dry_run_upscale_3b_and_7b_write_exact_2x_and_4x_outputs`, `dry_run_upscale_honours_clip_range`, `cancel_stops_batch_loop_and_removes_partial_output`, `missing_or_corrupt_weights_are_rejected_before_imports` |
| [upscale_tspan_smoke.rs](../crates/runtime/tests/upscale_tspan_smoke.rs#L374) | 계약 | 1 | `catalog_defaults_match_tspan_engine` |
| [upscale_tspan_smoke.rs](../crates/runtime/tests/upscale_tspan_smoke.rs#L162) | 통합 | 5 | `invalid_payloads_are_rejected_with_invalid_input`, `dry_run_upscale_writes_exact_2x_and_4x_ffv1_and_mp4_with_progress`, `dry_run_upscale_honours_clip_range`, `cancel_stops_the_frame_loop_and_removes_the_partial_output`, `missing_model_weights_reports_model_missing` |
| [upscale_tspan_smoke.rs](../crates/runtime/tests/upscale_tspan_smoke.rs#L393) | 통합 | 1 | `default_weight_download_respects_private_mode_and_allow_download_false` |
| [v121_lifecycle_regressions.rs](../crates/runtime/tests/v121_lifecycle_regressions.rs#L124) | 통합 | 4 | `duplicate_result_and_nonzero_exit_never_commit_a_checkpoint`, `retired_results_before_and_after_current_result_never_replace_it`, `private_partial_write_is_removed_on_crash_and_cancel`, `characterization_current_behavior_video_failure_cancels_pending_translation` |
| [watermark_diffueraser_smoke.rs](../crates/runtime/tests/watermark_diffueraser_smoke.rs#L405) | 계약 | 1 | `catalog_defaults_match_diffueraser_engine` |
| [watermark_diffueraser_smoke.rs](../crates/runtime/tests/watermark_diffueraser_smoke.rs#L167) | 통합 | 5 | `invalid_payloads_are_rejected_with_invalid_input`, `dry_run_inpaint_writes_ffv1_and_mp4_with_chunk_progress`, `dry_run_inpaint_honours_clip_range`, `cancel_stops_chunk_loop_and_removes_partial_output`, `non_dry_run_reports_model_missing_or_unsupported` |
| [watermark_lama_smoke.rs](../crates/runtime/tests/watermark_lama_smoke.rs#L347) | 계약 | 1 | `params_helper_builds_catalog_defaults` |
| [watermark_lama_smoke.rs](../crates/runtime/tests/watermark_lama_smoke.rs#L125) | 통합 | 4 | `invalid_payloads_are_rejected_with_invalid_input`, `dry_run_pipeline_writes_lossless_and_h264_outputs_with_progress`, `dry_run_honours_clip_range`, `cancel_stops_the_frame_loop_and_removes_the_partial_output` |
| [watermark_propainterx_smoke.rs](../crates/runtime/tests/watermark_propainterx_smoke.rs#L179) | 통합 | 4 | `invalid_input_and_offline_guards_precede_video_decode`, `dry_run_inpaint_writes_ffv1_and_mp4_with_chunk_progress`, `dry_run_inpaint_honours_clip_range`, `cancel_stops_chunk_loop_and_removes_partial_output` |

### `engines/sdk/`

| 파일 | 계층 | 건수 | 테스트 |
| --- | --- | ---: | --- |
| [test_cli_progress.py](../engines/sdk/test_cli_progress.py#L93) | 단위 | 2 | `test_check_and_health_are_not_progress`, `test_download_does_not_pin_remaster` |
| [test_cli_progress.py](../engines/sdk/test_cli_progress.py#L18) | 단위 | 5 | `test_cr_before_eof`, `test_mixed_boundaries_and_final_fragment`, `test_long_line_is_bounded_and_next_line_survives`, `test_huggingface_file_and_ansi`, `test_fetching_files` |
| [test_cli_progress.py](../engines/sdk/test_cli_progress.py#L66) | 단위 | 4 | `test_urllib_and_unknown_total`, `test_inference_and_noise`, `test_path_and_private_filename`, `test_throttle` |
| [test_cli_progress.py](../engines/sdk/test_cli_progress.py#L119) | 계약 | 2 | `test_private_drain_preserves_tail_and_inference`, `test_cancelled_drain_keeps_diagnostics` |
| [test_watermark_detect.py](../engines/sdk/test_watermark_detect.py#L20) | 단위 | 5 | `test_bounds`, `test_text_priority_and_final_preservation`, `test_threshold_inclusive_and_clear_after_expansion`, `test_motion_until_keep_zone`, `test_interpolation_matches_once_by_distance_and_iou` |
| [test_watermark_detect.py](../engines/sdk/test_watermark_detect.py#L135) | 단위 | 1 | `test_dry_run_and_disabled` |
| [test_watermark_detect.py](../engines/sdk/test_watermark_detect.py#L30) | 계약 | 5 | `test_invalid_options`, `test_auto_requires_targets_or_manual_mask`, `test_ocr_requires_explicit_targets_and_excludes_subtitles`, `test_visual_prompt_cannot_fall_back_to_unrestricted_ocr`, `test_missing_model_before_heavy_import` |
| [test_watermark_detect.py](../engines/sdk/test_watermark_detect.py#L151) | 계약 | 5 | `test_unsupported_and_auto_fallback`, `test_easyocr_download_guard`, `test_florence_tasks`, `test_diffueraser_rejects_executable_models_without_importing_them`, `test_seed_source_override_never_falls_back` |
| [test_watermark_detect.py](../engines/sdk/test_watermark_detect.py#L248) | 계약 | 2 | `test_auto_download_preserves_overlapping_source_weights`, `test_verified_download_and_offline` |
| [test_watermark_detect.py](../engines/sdk/test_watermark_detect.py#L309) | 통합 | 1 | `test_cli_mask_and_compositing` |

### `tests/fixtures/`

| 파일 | 계층 | 실행 단위 | 검사 |
| --- | --- | --- | --- |
| [mock_engine.py](../tests/fixtures/mock_engine.py#L175) | 계약 | 독립 실행 1회 | NDJSON 이벤트 순서, 시도 ID, 표준 오류 분리, 3 MiB 출력, 실패 및 취소 |
| [lama_video_tool.py](../tests/fixtures/lama_video_tool.py) | 통합 보조 | 영상 생성·검증 도구 | Rust 테스트에서 호출하는 입력 및 결과 검사 도구 |
