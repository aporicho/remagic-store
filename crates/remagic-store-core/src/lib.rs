//! ReMagic Store's platform-neutral catalog, compatibility, state, and UI model.
//!
//! This crate intentionally does not own display, input, networking, or package
//! installation. ReMagic provides those privileged services and adapts the
//! domain requests emitted here to its control protocol.

mod catalog;
mod compatibility;
mod signature;
mod state;
mod ui;

pub use catalog::{
    AppIdV1, ArtifactTargetV1, ArtifactV1, CatalogAppV1, CatalogError, CatalogPublisherV1,
    CatalogV1, DataRetentionV1, DeviceKindV1, PermissionV1, UninstallPolicyV1, CATALOG_SCHEMA_V1,
    FIRST_PARTY_APP_IDS, FIRST_PARTY_PACKAGES,
};
pub use compatibility::{CompatibilityReportV1, DeviceContextV1, IncompatibilityV1};
pub use signature::{
    CatalogSignatureV1, SignatureAlgorithmV1, SignatureError, TrustedKeyV1, TrustedKeysV1,
    VerifiedCatalogV1, SIGNATURE_SCHEMA_V1, TRUSTED_KEYS_SCHEMA_V1,
};
pub use state::{
    AppStatusV1, ConfigurationStateV1, InstalledAppV1, PackagePhaseV1, PackageProgressV1,
    StoreAppStateV1, StoreError, StoreStateV1,
};
pub use ui::{PrimaryActionV1, ProgressBarV1, StoreCardV1, StorePageV1, StoreScreenV1, StoreUiV1};

pub const STORE_APP_ID: &str = "remagic-store";
pub const STORE_FORMAL_NAME: &str = "ReMagic Store";
pub const STORE_DISPLAY_NAME: &str = "应用商店";
pub const STORE_IS_SYSTEM_APP: bool = true;
pub const STORE_IS_USER_REMOVABLE: bool = false;
