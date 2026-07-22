use crate::{AppIdV1, CatalogV1, CompatibilityReportV1, DeviceContextV1, IncompatibilityV1};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigurationStateV1 {
    NotRequired,
    Required,
    Configured,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InstalledAppV1 {
    pub id: AppIdV1,
    pub version: Version,
    pub configuration: ConfigurationStateV1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackagePhaseV1 {
    Checking,
    Downloading,
    Verifying,
    Installing,
    Validating,
}

impl PackagePhaseV1 {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Checking => "正在检查",
            Self::Downloading => "正在下载",
            Self::Verifying => "正在验证",
            Self::Installing => "正在安装",
            Self::Validating => "正在启动检查",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PackageProgressV1 {
    pub app_id: AppIdV1,
    pub phase: PackagePhaseV1,
    pub completed: u64,
    /// Zero means that the backend cannot provide a total for this phase.
    pub total: u64,
}

impl PackageProgressV1 {
    pub fn fraction(&self) -> Option<f32> {
        (self.total > 0).then(|| self.completed as f32 / self.total as f32)
    }

    fn validate(&self) -> Result<(), StoreError> {
        if self.total > 0 && self.completed > self.total {
            return Err(StoreError::InvalidProgress {
                completed: self.completed,
                total: self.total,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AppStatusV1 {
    NotInstalled,
    Installed {
        version: Version,
    },
    NeedsConfiguration {
        version: Version,
    },
    UpdateAvailable {
        installed: Version,
        available: Version,
    },
    Incompatible {
        reasons: Vec<IncompatibilityV1>,
    },
    Failed {
        phase: Option<PackagePhaseV1>,
        message: String,
        retryable: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StoreAppStateV1 {
    pub id: AppIdV1,
    pub name: String,
    pub summary: String,
    pub available_version: Version,
    pub status: AppStatusV1,
    #[serde(default)]
    pub progress: Option<PackageProgressV1>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StoreStateV1 {
    pub catalog_revision: u64,
    pub apps: Vec<StoreAppStateV1>,
}

impl StoreStateV1 {
    pub fn reconcile(
        catalog: &CatalogV1,
        device: &DeviceContextV1,
        installed: &[InstalledAppV1],
    ) -> Result<Self, StoreError> {
        let mut installed_by_id = BTreeMap::new();
        for application in installed {
            if installed_by_id
                .insert(&application.id, application)
                .is_some()
            {
                return Err(StoreError::DuplicateInstalledApp(
                    application.id.to_string(),
                ));
            }
        }

        let mut apps = Vec::with_capacity(catalog.applications.len());
        for application in &catalog.applications {
            let compatibility = CompatibilityReportV1::evaluate(application, device);
            let status = if !compatibility.compatible {
                AppStatusV1::Incompatible {
                    reasons: compatibility.reasons,
                }
            } else if let Some(installed) = installed_by_id.get(&application.id) {
                if installed.version < application.version {
                    AppStatusV1::UpdateAvailable {
                        installed: installed.version.clone(),
                        available: application.version.clone(),
                    }
                } else if application.requires_configuration
                    && installed.configuration == ConfigurationStateV1::Required
                {
                    AppStatusV1::NeedsConfiguration {
                        version: installed.version.clone(),
                    }
                } else {
                    AppStatusV1::Installed {
                        version: installed.version.clone(),
                    }
                }
            } else {
                AppStatusV1::NotInstalled
            };
            apps.push(StoreAppStateV1 {
                id: application.id.clone(),
                name: application.name.clone(),
                summary: application.summary.clone(),
                available_version: application.version.clone(),
                status,
                progress: None,
            });
        }
        Ok(Self {
            catalog_revision: catalog.revision,
            apps,
        })
    }

    pub fn app(&self, id: &AppIdV1) -> Option<&StoreAppStateV1> {
        self.apps.iter().find(|application| &application.id == id)
    }

    pub fn apply_progress(&mut self, progress: PackageProgressV1) -> Result<(), StoreError> {
        progress.validate()?;
        let application = self
            .apps
            .iter_mut()
            .find(|application| application.id == progress.app_id)
            .ok_or_else(|| StoreError::UnknownApp(progress.app_id.to_string()))?;
        if let Some(previous) = &application.progress {
            if phase_rank(progress.phase) < phase_rank(previous.phase) {
                return Err(StoreError::ProgressRegressed);
            }
            if progress.phase == previous.phase && progress.completed < previous.completed {
                return Err(StoreError::ProgressRegressed);
            }
        }
        application.progress = Some(progress);
        Ok(())
    }

    pub fn mark_installed(
        &mut self,
        id: &AppIdV1,
        configuration: ConfigurationStateV1,
    ) -> Result<(), StoreError> {
        let application = self
            .apps
            .iter_mut()
            .find(|application| &application.id == id)
            .ok_or_else(|| StoreError::UnknownApp(id.to_string()))?;
        application.progress = None;
        application.status = if configuration == ConfigurationStateV1::Required {
            AppStatusV1::NeedsConfiguration {
                version: application.available_version.clone(),
            }
        } else {
            AppStatusV1::Installed {
                version: application.available_version.clone(),
            }
        };
        Ok(())
    }

    pub fn mark_failed(
        &mut self,
        id: &AppIdV1,
        message: impl Into<String>,
        retryable: bool,
    ) -> Result<(), StoreError> {
        let application = self
            .apps
            .iter_mut()
            .find(|application| &application.id == id)
            .ok_or_else(|| StoreError::UnknownApp(id.to_string()))?;
        let phase = application.progress.as_ref().map(|progress| progress.phase);
        application.progress = None;
        application.status = AppStatusV1::Failed {
            phase,
            message: message.into(),
            retryable,
        };
        Ok(())
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        let mut ids = BTreeSet::new();
        for app in &self.apps {
            if !ids.insert(&app.id) {
                return Err(StoreError::DuplicateStateApp(app.id.to_string()));
            }
            if let Some(progress) = &app.progress {
                progress.validate()?;
                if progress.app_id != app.id {
                    return Err(StoreError::ProgressAppMismatch);
                }
            }
        }
        Ok(())
    }
}

fn phase_rank(phase: PackagePhaseV1) -> u8 {
    match phase {
        PackagePhaseV1::Checking => 0,
        PackagePhaseV1::Downloading => 1,
        PackagePhaseV1::Verifying => 2,
        PackagePhaseV1::Installing => 3,
        PackagePhaseV1::Validating => 4,
    }
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum StoreError {
    #[error("installed-app inventory contains a duplicate: {0}")]
    DuplicateInstalledApp(String),
    #[error("store state contains a duplicate app: {0}")]
    DuplicateStateApp(String),
    #[error("unknown application: {0}")]
    UnknownApp(String),
    #[error("invalid package progress {completed}/{total}")]
    InvalidProgress { completed: u64, total: u64 },
    #[error("package progress regressed")]
    ProgressRegressed,
    #[error("package progress belongs to another application")]
    ProgressAppMismatch,
}
