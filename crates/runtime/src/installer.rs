use crate::catalog::CatalogEntry;
use crate::supervisor::EngineCommand;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum InstallerError {
    #[error("Engine must use its own environment or a user-supplied SDK")]
    InvalidEngine,
    #[error("Engine environment or SDK was not found")]
    Missing,
}

pub struct InstallationLayout {
    root: PathBuf,
    uv: PathBuf,
}

pub struct ProvisionCommand {
    pub command: EngineCommand,
    pub environment: PathBuf,
}

impl ProvisionCommand {
    pub async fn run(&self) -> std::io::Result<std::process::ExitStatus> {
        tokio::process::Command::new(&self.command.program)
            .args(&self.command.args)
            .env("UV_PROJECT_ENVIRONMENT", &self.environment)
            .kill_on_drop(true)
            .status()
            .await
    }
}

impl InstallationLayout {
    pub fn new(root: impl Into<PathBuf>, uv: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            uv: uv.into(),
        }
    }
    pub fn engine_directory(&self, engine: &CatalogEntry) -> Result<PathBuf, InstallerError> {
        if engine.byob
            || engine.id.is_empty()
            || !engine
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(InstallerError::InvalidEngine);
        }
        Ok(self.root.join(&engine.id))
    }
    pub fn provision_command(
        &self,
        engine: &CatalogEntry,
        adapter_dir: &Path,
    ) -> Result<ProvisionCommand, InstallerError> {
        let directory = self.engine_directory(engine)?;
        let lock = adapter_dir.join("uv.lock");
        if !lock.is_file() || !adapter_dir.join("pyproject.toml").is_file() {
            return Err(InstallerError::Missing);
        }
        let args = vec![
            OsString::from("sync"),
            "--frozen".into(),
            "--project".into(),
            adapter_dir.as_os_str().into(),
        ];
        Ok(ProvisionCommand {
            command: EngineCommand {
                program: self.uv.clone(),
                args,
            },
            environment: directory.join(".venv"),
        })
    }
    pub fn environment(&self, engine: &CatalogEntry) -> Result<PathBuf, InstallerError> {
        Ok(self.engine_directory(engine)?.join(".venv"))
    }
    pub fn byob_path(
        &self,
        engine: &CatalogEntry,
        user_path: &Path,
    ) -> Result<PathBuf, InstallerError> {
        if !engine.byob {
            return Err(InstallerError::InvalidEngine);
        }
        let path = user_path
            .canonicalize()
            .map_err(|_| InstallerError::Missing)?;
        if !path.is_file() && !path.is_dir() {
            return Err(InstallerError::Missing);
        }
        Ok(path)
    }
}
