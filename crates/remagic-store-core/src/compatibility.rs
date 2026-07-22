use crate::{ArtifactV1, CatalogAppV1, DeviceKindV1};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeviceContextV1 {
    pub device: DeviceKindV1,
    pub os_version: String,
    pub remagic_api: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum IncompatibilityV1 {
    UnsupportedDevice { device: DeviceKindV1 },
    UnsupportedOs { installed: String },
    RemagicApiTooOld { installed: u32, required: u32 },
    MissingArtifact { device: DeviceKindV1 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatibilityReportV1<'a> {
    pub compatible: bool,
    pub reasons: Vec<IncompatibilityV1>,
    pub artifact: Option<&'a ArtifactV1>,
}

impl<'a> CompatibilityReportV1<'a> {
    pub fn evaluate(application: &'a CatalogAppV1, device: &DeviceContextV1) -> Self {
        let mut reasons = Vec::new();
        if !application.supported_devices.contains(&device.device) {
            reasons.push(IncompatibilityV1::UnsupportedDevice {
                device: device.device,
            });
        }
        if !application.supported_os.is_empty()
            && !application.supported_os.contains(&device.os_version)
        {
            reasons.push(IncompatibilityV1::UnsupportedOs {
                installed: device.os_version.clone(),
            });
        }
        if device.remagic_api < application.required_remagic_api {
            reasons.push(IncompatibilityV1::RemagicApiTooOld {
                installed: device.remagic_api,
                required: application.required_remagic_api,
            });
        }
        let artifact = application.artifact_for(device.device);
        if artifact.is_none() {
            reasons.push(IncompatibilityV1::MissingArtifact {
                device: device.device,
            });
        }
        Self {
            compatible: reasons.is_empty(),
            reasons,
            artifact,
        }
    }
}
