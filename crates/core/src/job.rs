use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobBranch {
    Video,
    Subtitles,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum JobError {
    #[error("Job must enable at least one branch")]
    NoActiveBranch,
    #[error("transition is not allowed in the current Job state")]
    InvalidTransition,
    #[error("branch is disabled or already finished")]
    InvalidBranch,
    #[error("local fallback queue is empty or cannot accept more work")]
    InvalidFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BranchState {
    Disabled,
    Pending,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobStateMachine {
    state: JobState,
    video: BranchState,
    subtitles: BranchState,
    local_fallback_pending: usize,
}

impl JobStateMachine {
    pub fn new(video_enabled: bool, subtitles_enabled: bool) -> Result<Self, JobError> {
        if !video_enabled && !subtitles_enabled {
            return Err(JobError::NoActiveBranch);
        }
        let branch = |enabled| {
            if enabled {
                BranchState::Pending
            } else {
                BranchState::Disabled
            }
        };
        Ok(Self {
            state: JobState::Queued,
            video: branch(video_enabled),
            subtitles: branch(subtitles_enabled),
            local_fallback_pending: 0,
        })
    }

    pub fn state(&self) -> JobState {
        self.state
    }

    pub fn start(&mut self) -> Result<(), JobError> {
        if self.state != JobState::Queued {
            return Err(JobError::InvalidTransition);
        }
        self.state = JobState::Running;
        Ok(())
    }

    pub fn finish_branch(&mut self, branch: JobBranch) -> Result<(), JobError> {
        self.require_running()?;
        let state = match branch {
            JobBranch::Video => &mut self.video,
            JobBranch::Subtitles => &mut self.subtitles,
        };
        if *state != BranchState::Pending {
            return Err(JobError::InvalidBranch);
        }
        *state = BranchState::Finished;
        self.check_completion();
        Ok(())
    }

    pub fn enqueue_local_fallback(&mut self, count: usize) -> Result<(), JobError> {
        self.require_running()?;
        if self.subtitles != BranchState::Pending || count == 0 {
            return Err(JobError::InvalidFallback);
        }
        self.local_fallback_pending = self
            .local_fallback_pending
            .checked_add(count)
            .ok_or(JobError::InvalidFallback)?;
        Ok(())
    }

    pub fn finish_local_fallback(&mut self) -> Result<(), JobError> {
        self.require_running()?;
        self.local_fallback_pending = self
            .local_fallback_pending
            .checked_sub(1)
            .ok_or(JobError::InvalidFallback)?;
        self.check_completion();
        Ok(())
    }

    pub fn local_fallback_pending(&self) -> usize {
        self.local_fallback_pending
    }

    pub fn fail(&mut self) -> Result<(), JobError> {
        self.require_running()?;
        self.state = JobState::Failed;
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), JobError> {
        if !matches!(self.state, JobState::Queued | JobState::Running) {
            return Err(JobError::InvalidTransition);
        }
        self.state = JobState::Cancelled;
        Ok(())
    }

    fn require_running(&self) -> Result<(), JobError> {
        if self.state == JobState::Running {
            Ok(())
        } else {
            Err(JobError::InvalidTransition)
        }
    }

    fn check_completion(&mut self) {
        if self.video != BranchState::Pending
            && self.subtitles != BranchState::Pending
            && self.local_fallback_pending == 0
        {
            self.state = JobState::Completed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_waits_for_video_subtitles_and_every_local_fallback() {
        let mut job = JobStateMachine::new(true, true).unwrap();
        job.start().unwrap();
        job.enqueue_local_fallback(2).unwrap();
        job.finish_branch(JobBranch::Video).unwrap();
        assert_eq!(job.state(), JobState::Running);
        job.finish_branch(JobBranch::Subtitles).unwrap();
        assert_eq!(job.state(), JobState::Running);
        assert!(job.enqueue_local_fallback(1).is_err());
        job.finish_local_fallback().unwrap();
        assert_eq!(job.state(), JobState::Running);
        job.finish_local_fallback().unwrap();
        assert_eq!(job.state(), JobState::Completed);
        assert!(job.finish_local_fallback().is_err());
    }

    #[test]
    fn video_only_job_does_not_wait_for_disabled_subtitles() {
        let mut job = JobStateMachine::new(true, false).unwrap();
        job.start().unwrap();
        assert!(job.enqueue_local_fallback(1).is_err());
        job.finish_branch(JobBranch::Video).unwrap();
        assert_eq!(job.state(), JobState::Completed);
    }

    #[test]
    fn terminal_jobs_cannot_complete_from_late_branch_events() {
        for cancelled in [true, false] {
            let mut job = JobStateMachine::new(true, false).unwrap();
            job.start().unwrap();
            if cancelled {
                job.cancel().unwrap();
            } else {
                job.fail().unwrap();
            }
            assert!(job.finish_branch(JobBranch::Video).is_err());
            assert_eq!(
                job.state(),
                if cancelled {
                    JobState::Cancelled
                } else {
                    JobState::Failed
                }
            );
        }
    }
}
