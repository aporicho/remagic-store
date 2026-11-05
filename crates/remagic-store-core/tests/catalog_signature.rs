use remagic_store_core::{
    AppIdV1, CatalogError, CompatibilityReportV1, DeviceContextV1, DeviceKindV1, SignatureError,
    TrustedKeysV1, VerifiedCatalogV1, FIRST_PARTY_APP_IDS, STORE_APP_ID,
};

const CATALOG: &[u8] = include_bytes!("../../../catalog/catalog-v1.json");
const SIGNATURE: &[u8] = include_bytes!("../../../catalog/catalog-v1.sig.json");
const KEYS: &[u8] = include_bytes!("../../../catalog/trusted-keys.json");

fn verified() -> VerifiedCatalogV1 {
    let keys: TrustedKeysV1 = serde_json::from_slice(KEYS).unwrap();
    VerifiedCatalogV1::verify(CATALOG, SIGNATURE, &keys, 1_800_000_000).unwrap()
}

#[test]
fn signed_fixture_contains_the_required_first_party_apps() {
    let verified = verified();
    assert_eq!(verified.catalog.revision, 18);
    let ids: Vec<_> = verified
        .catalog
        .applications
        .iter()
        .map(|application| application.id.as_str())
        .collect();
    assert!(FIRST_PARTY_APP_IDS
        .iter()
        .all(|required| ids.contains(required)));
    let koreader = verified
        .catalog
        .applications
        .iter()
        .find(|application| application.id.as_str() == "koreader")
        .unwrap();
    assert_eq!(koreader.name, "KOReader");
    assert_eq!(koreader.package, "koreader-for-remagic");
    let magicpaper = verified
        .catalog
        .applications
        .iter()
        .find(|application| application.id.as_str() == "magicpaper")
        .unwrap();
    assert_eq!(magicpaper.version.to_string(), "0.8.4");
    assert_eq!(magicpaper.required_remagic_api, 6);
    let upload = verified
        .catalog
        .applications
        .iter()
        .find(|application| application.id.as_str() == "upload")
        .unwrap();
    assert_eq!(upload.name, "文件传输");
    assert_eq!(upload.package, "remagic-upload");
    assert_eq!(upload.required_remagic_api, 5);
    assert_eq!(verified.key_id, "remagic-store-2026-01");
}

#[test]
fn first_party_catalog_may_add_more_user_apps() {
    let mut catalog = verified().catalog;
    let mut extra = catalog
        .applications
        .iter()
        .find(|application| application.id.as_str() == "upload")
        .unwrap()
        .clone();
    extra.id = AppIdV1::new("notes").unwrap();
    extra.package = "notes".into();
    extra.name = "Notes".into();
    extra.summary = "更多平级应用".into();
    catalog.applications.push(extra);

    assert!(catalog.validate().is_ok());
    assert!(catalog.validate_first_party_v1().is_ok());
}

#[test]
fn system_store_is_not_a_catalog_application() {
    let mut catalog = verified().catalog;
    catalog.applications[0].id = AppIdV1::new(STORE_APP_ID).unwrap();

    assert_eq!(catalog.validate(), Err(CatalogError::SystemAppInCatalog));
}

#[test]
fn signature_covers_the_exact_catalog_bytes() {
    let keys: TrustedKeysV1 = serde_json::from_slice(KEYS).unwrap();
    let mut tampered = CATALOG.to_vec();
    let marker = tampered
        .windows(b"MagicPaper".len())
        .position(|window| window == b"MagicPaper")
        .unwrap();
    tampered[marker] = b'N';
    assert_eq!(
        VerifiedCatalogV1::verify(&tampered, SIGNATURE, &keys, 1_800_000_000),
        Err(SignatureError::DigestMismatch)
    );
}

#[test]
fn expired_catalog_is_rejected_after_signature_verification() {
    let keys: TrustedKeysV1 = serde_json::from_slice(KEYS).unwrap();
    assert_eq!(
        VerifiedCatalogV1::verify(CATALOG, SIGNATURE, &keys, 1_893_456_000),
        Err(SignatureError::CatalogExpired)
    );
}

#[test]
fn signed_catalog_revision_cannot_move_behind_the_persisted_floor() {
    let keys: TrustedKeysV1 = serde_json::from_slice(KEYS).unwrap();
    let current_revision = verified().catalog.revision;
    assert_eq!(
        VerifiedCatalogV1::verify_with_floor(
            CATALOG,
            SIGNATURE,
            &keys,
            1_800_000_000,
            current_revision + 1,
        ),
        Err(SignatureError::CatalogRevisionRollback {
            found: current_revision,
            minimum: current_revision + 1,
        })
    );
}

#[test]
fn first_party_policy_requires_both_supported_devices() {
    let mut catalog = verified().catalog;
    catalog.applications[0].supported_devices = vec![DeviceKindV1::PaperProMove];
    assert!(catalog.validate().is_ok());
    assert!(catalog.validate_first_party_v1().is_err());
}

#[test]
fn universal_artifacts_cover_paper_pro_and_move() {
    let catalog = verified().catalog;
    for device in [DeviceKindV1::PaperPro, DeviceKindV1::PaperProMove] {
        let context = DeviceContextV1 {
            device,
            os_version: "3.27.0.0".into(),
            remagic_api: 6,
        };
        for application in &catalog.applications {
            let report = CompatibilityReportV1::evaluate(application, &context);
            assert!(
                report.compatible,
                "{}: {:?}",
                application.id, report.reasons
            );
            assert!(report.artifact.is_some());
        }
    }
}

#[test]
fn magicpaper_requires_runtime_api_six_exactly() {
    let catalog = verified().catalog;
    let magicpaper = catalog
        .application(&AppIdV1::new("magicpaper").unwrap())
        .unwrap();
    let context = |remagic_api| DeviceContextV1 {
        device: DeviceKindV1::PaperProMove,
        os_version: "3.27.3.0".into(),
        remagic_api,
    };
    assert!(!CompatibilityReportV1::evaluate(magicpaper, &context(5)).compatible);
    assert!(CompatibilityReportV1::evaluate(magicpaper, &context(6)).compatible);
}

#[test]
fn os_and_remagic_api_are_fail_closed() {
    let catalog = verified().catalog;
    let mut app = catalog
        .application(&AppIdV1::new("magicpaper").unwrap())
        .unwrap()
        .clone();
    app.supported_os = vec!["3.27.0.0".into()];
    let context = DeviceContextV1 {
        device: DeviceKindV1::PaperProMove,
        os_version: "3.28.0.0".into(),
        remagic_api: 1,
    };
    let report = CompatibilityReportV1::evaluate(&app, &context);
    assert!(!report.compatible);
    assert_eq!(report.reasons.len(), 2);
}
