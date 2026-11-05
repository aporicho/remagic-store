use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use thiserror::Error;

pub const CATALOG_SCHEMA_V1: u32 = 1;
pub const FIRST_PARTY_APP_IDS: [&str; 3] = ["magicpaper", "koreader", "upload"];
pub const FIRST_PARTY_PACKAGES: [(&str, &str); 3] = [
    ("magicpaper", "magicpaper"),
    ("koreader", "koreader-for-remagic"),
    ("upload", "remagic-upload"),
];

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppIdV1(String);

impl AppIdV1 {
    pub fn new(value: impl Into<String>) -> Result<Self, CatalogError> {
        let value = value.into();
        let valid = !value.is_empty()
            && value.len() <= 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            && !value.starts_with('-')
            && !value.ends_with('-');
        valid
            .then_some(Self(value.clone()))
            .ok_or(CatalogError::InvalidAppId(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppIdV1 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for AppIdV1 {
    type Error = CatalogError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<AppIdV1> for String {
    fn from(value: AppIdV1) -> Self {
        value.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKindV1 {
    PaperPro,
    PaperProMove,
}

impl DeviceKindV1 {
    pub fn codename(self) -> &'static str {
        match self {
            Self::PaperPro => "ferrari",
            Self::PaperProMove => "chiappa",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactTargetV1 {
    UniversalAarch64,
    PaperPro,
    PaperProMove,
}

impl ArtifactTargetV1 {
    pub fn supports(self, device: DeviceKindV1) -> bool {
        matches!(self, Self::UniversalAarch64)
            || matches!(
                (self, device),
                (Self::PaperPro, DeviceKindV1::PaperPro)
                    | (Self::PaperProMove, DeviceKindV1::PaperProMove)
            )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArtifactV1 {
    pub target: ArtifactTargetV1,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionV1 {
    Display,
    Pen,
    Touch,
    OutboundNetwork,
    InboundNetwork,
    LanPeerNetwork,
    BackgroundScheduling,
    ReadBooks,
    WriteBooks,
    WriteWallpapers,
    SyncKoreaderState,
    WriteAppData,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UninstallPolicyV1 {
    KeepData,
    Purge,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DataRetentionV1 {
    pub default_uninstall: UninstallPolicyV1,
    #[serde(default)]
    pub purge_available: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CatalogPublisherV1 {
    pub id: String,
    pub name: String,
    pub homepage: String,
    pub key_id: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CatalogAppV1 {
    pub id: AppIdV1,
    pub package: String,
    pub name: String,
    pub summary: String,
    pub version: Version,
    pub repository: String,
    pub supported_devices: Vec<DeviceKindV1>,
    /// Empty means the application inherits ReMagic's current-OS gate.
    #[serde(default)]
    pub supported_os: Vec<String>,
    pub required_remagic_api: u32,
    #[serde(default)]
    pub permissions: Vec<PermissionV1>,
    pub data_retention: DataRetentionV1,
    #[serde(default)]
    pub requires_configuration: bool,
    pub artifacts: Vec<ArtifactV1>,
}

impl CatalogAppV1 {
    pub fn artifact_for(&self, device: DeviceKindV1) -> Option<&ArtifactV1> {
        self.artifacts
            .iter()
            .find(|artifact| artifact.target == ArtifactTargetV1::UniversalAarch64)
            .or_else(|| {
                self.artifacts
                    .iter()
                    .find(|artifact| artifact.target.supports(device))
            })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CatalogV1 {
    pub schema: u32,
    pub revision: u64,
    pub generated_at_unix: u64,
    pub expires_at_unix: u64,
    pub publisher: CatalogPublisherV1,
    pub applications: Vec<CatalogAppV1>,
}

impl CatalogV1 {
    pub fn validate(&self) -> Result<(), CatalogError> {
        if self.schema != CATALOG_SCHEMA_V1 {
            return Err(CatalogError::UnsupportedSchema(self.schema));
        }
        if self.revision == 0 {
            return Err(CatalogError::ZeroRevision);
        }
        if self.generated_at_unix >= self.expires_at_unix {
            return Err(CatalogError::InvalidLifetime);
        }
        validate_publisher(&self.publisher)?;

        let mut ids = BTreeSet::new();
        for application in &self.applications {
            if !ids.insert(application.id.clone()) {
                return Err(CatalogError::DuplicateApp(application.id.to_string()));
            }
            validate_application(application)?;
        }
        Ok(())
    }

    pub fn validate_first_party_v1(&self) -> Result<(), CatalogError> {
        self.validate()?;
        let actual: BTreeSet<_> = self
            .applications
            .iter()
            .map(|application| application.id.as_str())
            .collect();
        let required: BTreeSet<_> = FIRST_PARTY_APP_IDS.into_iter().collect();
        if !required.is_subset(&actual) {
            return Err(CatalogError::FirstPartyPolicy);
        }
        if self.publisher.id != "remagic" {
            return Err(CatalogError::FirstPartyPublisher);
        }
        let required_devices: BTreeSet<_> = [DeviceKindV1::PaperPro, DeviceKindV1::PaperProMove]
            .into_iter()
            .collect();
        for application in &self.applications {
            if let Some(expected_package) = FIRST_PARTY_PACKAGES
                .iter()
                .find_map(|(id, package)| (*id == application.id.as_str()).then_some(*package))
            {
                if application.package != expected_package {
                    return Err(CatalogError::FirstPartyPackagePolicy(
                        application.id.to_string(),
                    ));
                }
            }
            let devices: BTreeSet<_> = application.supported_devices.iter().copied().collect();
            if devices != required_devices {
                return Err(CatalogError::FirstPartyDevicePolicy(
                    application.id.to_string(),
                ));
            }
            if application.data_retention.default_uninstall != UninstallPolicyV1::KeepData {
                return Err(CatalogError::FirstPartyDataPolicy(
                    application.id.to_string(),
                ));
            }
        }
        Ok(())
    }

    pub fn application(&self, id: &AppIdV1) -> Option<&CatalogAppV1> {
        self.applications.iter().find(|app| &app.id == id)
    }
}

fn validate_publisher(publisher: &CatalogPublisherV1) -> Result<(), CatalogError> {
    if publisher.id.is_empty() || publisher.name.trim().is_empty() || publisher.key_id.is_empty() {
        return Err(CatalogError::InvalidPublisher);
    }
    if !publisher.homepage.starts_with("https://") {
        return Err(CatalogError::InsecureUrl(publisher.homepage.clone()));
    }
    Ok(())
}

fn validate_application(application: &CatalogAppV1) -> Result<(), CatalogError> {
    if application.id.as_str() == "remagic-store" {
        return Err(CatalogError::SystemAppInCatalog);
    }
    if !valid_identifier(&application.package) {
        return Err(CatalogError::InvalidPackageName(application.id.to_string()));
    }
    if application.name.trim().is_empty() || application.summary.trim().is_empty() {
        return Err(CatalogError::EmptyAppText(application.id.to_string()));
    }
    if application.required_remagic_api == 0 {
        return Err(CatalogError::InvalidRemagicApi(application.id.to_string()));
    }
    if !application.repository.starts_with("https://") {
        return Err(CatalogError::InsecureUrl(application.repository.clone()));
    }
    let devices: BTreeSet<_> = application.supported_devices.iter().copied().collect();
    if devices.is_empty() || devices.len() != application.supported_devices.len() {
        return Err(CatalogError::InvalidDevices(application.id.to_string()));
    }
    let permissions: BTreeSet<_> = application.permissions.iter().copied().collect();
    if permissions.len() != application.permissions.len() {
        return Err(CatalogError::DuplicatePermission(
            application.id.to_string(),
        ));
    }
    let os_requirements: BTreeSet<_> = application
        .supported_os
        .iter()
        .map(String::as_str)
        .collect();
    if os_requirements.len() != application.supported_os.len()
        || application
            .supported_os
            .iter()
            .any(|value| value.trim().is_empty())
    {
        return Err(CatalogError::DuplicateOsRequirement(
            application.id.to_string(),
        ));
    }
    if application.data_retention.default_uninstall == UninstallPolicyV1::Purge
        && !application.data_retention.purge_available
    {
        return Err(CatalogError::InvalidDataRetention(
            application.id.to_string(),
        ));
    }
    if application.artifacts.is_empty() {
        return Err(CatalogError::MissingArtifact(application.id.to_string()));
    }
    let mut targets = BTreeSet::new();
    for artifact in &application.artifacts {
        if !targets.insert(artifact.target) {
            return Err(CatalogError::DuplicateArtifactTarget(
                application.id.to_string(),
            ));
        }
        validate_artifact(application, artifact)?;
    }
    for device in &application.supported_devices {
        if application.artifact_for(*device).is_none() {
            return Err(CatalogError::MissingDeviceArtifact {
                app: application.id.to_string(),
                device: *device,
            });
        }
    }
    Ok(())
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn validate_artifact(app: &CatalogAppV1, artifact: &ArtifactV1) -> Result<(), CatalogError> {
    if !artifact.url.starts_with("https://") {
        return Err(CatalogError::InsecureUrl(artifact.url.clone()));
    }
    if artifact.size_bytes == 0 {
        return Err(CatalogError::EmptyArtifact(app.id.to_string()));
    }
    let valid_hash = artifact.sha256.len() == 64
        && artifact
            .sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !valid_hash {
        return Err(CatalogError::InvalidSha256(app.id.to_string()));
    }
    Ok(())
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum CatalogError {
    #[error("unsupported catalog schema {0}")]
    UnsupportedSchema(u32),
    #[error("catalog revision must be greater than zero")]
    ZeroRevision,
    #[error("catalog expiration must be later than generation time")]
    InvalidLifetime,
    #[error("invalid application id: {0}")]
    InvalidAppId(String),
    #[error("catalog publisher metadata is incomplete")]
    InvalidPublisher,
    #[error("first-party catalog must be published by remagic")]
    FirstPartyPublisher,
    #[error("first-party catalog v1 must contain the required first-party user apps")]
    FirstPartyPolicy,
    #[error("system applications must not be listed in the app catalog")]
    SystemAppInCatalog,
    #[error("first-party application must support Paper Pro and Paper Pro Move: {0}")]
    FirstPartyDevicePolicy(String),
    #[error("first-party application must keep data on ordinary uninstall: {0}")]
    FirstPartyDataPolicy(String),
    #[error("first-party application has the wrong package identity: {0}")]
    FirstPartyPackagePolicy(String),
    #[error("duplicate application: {0}")]
    DuplicateApp(String),
    #[error("package name is invalid: {0}")]
    InvalidPackageName(String),
    #[error("application name or summary is empty: {0}")]
    EmptyAppText(String),
    #[error("required_remagic_api must be greater than zero: {0}")]
    InvalidRemagicApi(String),
    #[error("URL must use HTTPS: {0}")]
    InsecureUrl(String),
    #[error("supported_devices is empty or contains duplicates: {0}")]
    InvalidDevices(String),
    #[error("duplicate permission in application: {0}")]
    DuplicatePermission(String),
    #[error("empty or duplicate exact OS build in application: {0}")]
    DuplicateOsRequirement(String),
    #[error("invalid data retention policy: {0}")]
    InvalidDataRetention(String),
    #[error("application has no artifact: {0}")]
    MissingArtifact(String),
    #[error("application has duplicate artifact targets: {0}")]
    DuplicateArtifactTarget(String),
    #[error("application {app} has no artifact for {device:?}")]
    MissingDeviceArtifact { app: String, device: DeviceKindV1 },
    #[error("application artifact is empty: {0}")]
    EmptyArtifact(String),
    #[error("application artifact has an invalid SHA-256: {0}")]
    InvalidSha256(String),
}
