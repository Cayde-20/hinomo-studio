use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{io, sync::Mutex, time::Duration};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerAction {
    None,
    Sleep,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerOutcome {
    Skipped,
    Cancelled,
    Executed(PowerAction),
}

pub struct PowerExecutionPlan {
    pub action: PowerAction,
    pub grace_seconds: u64,
}

#[async_trait]
pub trait PowerExecutor: Send + Sync {
    async fn execute(&self, action: PowerAction) -> io::Result<()>;
}

impl PowerExecutionPlan {
    pub fn build_os_command_for_platform(
        action: PowerAction,
        platform: &str,
    ) -> Option<(&'static str, &'static [&'static str])> {
        match (platform, action) {
            ("windows", PowerAction::Shutdown) => Some(("shutdown.exe", &["/s", "/t", "0"])),
            ("linux", PowerAction::Sleep) => Some(("systemctl", &["suspend"])),
            ("linux", PowerAction::Shutdown) => Some(("systemctl", &["poweroff"])),
            _ => None,
        }
    }
    pub async fn run(
        &self,
        executor: &dyn PowerExecutor,
        cancel: &CancellationToken,
        mut tick: impl FnMut(u64),
    ) -> io::Result<PowerOutcome> {
        if self.action == PowerAction::None {
            return Ok(PowerOutcome::Skipped);
        }
        for remaining in (0..=self.grace_seconds).rev() {
            if cancel.is_cancelled() {
                return Ok(PowerOutcome::Cancelled);
            }
            tick(remaining);
            if remaining == 0 {
                break;
            }
            tokio::select! {
                _ = cancel.cancelled() => return Ok(PowerOutcome::Cancelled),
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
        if cancel.is_cancelled() {
            return Ok(PowerOutcome::Cancelled);
        }
        executor.execute(self.action).await?;
        Ok(PowerOutcome::Executed(self.action))
    }
}

#[cfg(windows)]
fn windows_sleep(call: impl FnOnce(u8, u8, u8) -> u8) -> io::Result<()> {
    if call(0, 0, 0) == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub struct OsPowerExecutor;
#[async_trait]
impl PowerExecutor for OsPowerExecutor {
    async fn execute(&self, action: PowerAction) -> io::Result<()> {
        #[cfg(windows)]
        if action == PowerAction::Sleep {
            #[link(name = "powrprof")]
            unsafe extern "system" {
                fn SetSuspendState(hibernate: u8, force: u8, disable_wake: u8) -> u8;
            }
            return tokio::task::spawn_blocking(|| {
                windows_sleep(|h, f, w| {
                    // SAFETY: Win32 BOOLEAN is one byte and no pointers cross this ABI.
                    unsafe { SetSuspendState(h, f, w) }
                })
            })
            .await
            .map_err(io::Error::other)?;
        }
        let (program, args) =
            PowerExecutionPlan::build_os_command_for_platform(action, std::env::consts::OS)
                .ok_or_else(|| io::Error::other("unsupported power action"))?;
        let status = tokio::process::Command::new(program)
            .args(args)
            .status()
            .await?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("power command failed ({status})")))
        }
    }
}

#[derive(Default)]
pub struct RecordingPowerExecutor(pub Mutex<Vec<PowerAction>>);
#[async_trait]
impl PowerExecutor for RecordingPowerExecutor {
    async fn execute(&self, action: PowerAction) -> io::Result<()> {
        self.0.lock().unwrap().push(action);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PowerAction::{Shutdown, Sleep};

    #[test]
    #[cfg(windows)]
    fn sleep_uses_native_boolean_abi_and_reports_os_error() {
        assert!(PowerExecutionPlan::build_os_command_for_platform(Sleep, "windows").is_none());
        windows_sleep(|a, b, c| {
            assert_eq!((a, b, c), (0, 0, 0));
            1
        })
        .unwrap();
        assert!(windows_sleep(|_, _, _| 0)
            .unwrap_err()
            .raw_os_error()
            .is_some());
    }

    #[test]
    fn platform_commands() {
        for (platform, action, expected) in [
            ("windows", Shutdown, "shutdown.exe /s /t 0"),
            ("linux", Sleep, "systemctl suspend"),
            ("linux", Shutdown, "systemctl poweroff"),
        ] {
            let (exe, args) =
                PowerExecutionPlan::build_os_command_for_platform(action, platform).unwrap();
            assert_eq!(format!("{exe} {}", args.join(" ")), expected);
        }
        assert!(PowerExecutionPlan::build_os_command_for_platform(Sleep, "unknown").is_none());
        assert!(
            PowerExecutionPlan::build_os_command_for_platform(PowerAction::None, "windows")
                .is_none()
        );
    }
    #[tokio::test]
    async fn countdown_executes_once_at_zero() {
        let recorder = RecordingPowerExecutor::default();
        let mut ticks = vec![];
        let plan = PowerExecutionPlan {
            action: Sleep,
            grace_seconds: 2,
        };
        assert_eq!(
            plan.run(&recorder, &CancellationToken::new(), |n| ticks.push(n))
                .await
                .unwrap(),
            PowerOutcome::Executed(Sleep)
        );
        assert_eq!(ticks, [2, 1, 0]);
        assert_eq!(*recorder.0.lock().unwrap(), [Sleep]);
    }
    #[tokio::test]
    async fn cancellation_including_zero_prevents_execution() {
        let recorder = RecordingPowerExecutor::default();
        for seconds in [0, 60] {
            let token = CancellationToken::new();
            let plan = PowerExecutionPlan {
                action: Shutdown,
                grace_seconds: seconds,
            };
            assert_eq!(
                plan.run(&recorder, &token, |_| token.cancel())
                    .await
                    .unwrap(),
                PowerOutcome::Cancelled
            );
            assert_eq!(
                plan.run(&recorder, &token, |_| panic!()).await.unwrap(),
                PowerOutcome::Cancelled
            );
        }
        let plan = PowerExecutionPlan {
            action: PowerAction::None,
            grace_seconds: 0,
        };
        assert_eq!(
            plan.run(&recorder, &CancellationToken::new(), |_| panic!())
                .await
                .unwrap(),
            PowerOutcome::Skipped
        );
        assert!(recorder.0.lock().unwrap().is_empty());
    }
}
