use remagic_store_core::{
    AppIdV1, AppStatusV1, ConfigurationStateV1, DeviceContextV1, DeviceKindV1, InstalledAppV1,
    PackagePhaseV1, PackageProgressV1, PrimaryActionV1, StoreScreenV1, StoreStateV1, StoreUiV1,
    TrustedKeysV1, VerifiedCatalogV1,
};
use semver::Version;

const CATALOG: &[u8] = include_bytes!("../../../catalog/catalog-v1.json");
const SIGNATURE: &[u8] = include_bytes!("../../../catalog/catalog-v1.sig.json");
const KEYS: &[u8] = include_bytes!("../../../catalog/trusted-keys.json");

fn fixture() -> (remagic_store_core::CatalogV1, DeviceContextV1) {
    let keys: TrustedKeysV1 = serde_json::from_slice(KEYS).unwrap();
    let verified = VerifiedCatalogV1::verify(CATALOG, SIGNATURE, &keys, 1_800_000_000).unwrap();
    let device = DeviceContextV1 {
        device: DeviceKindV1::PaperProMove,
        os_version: "3.27.0.0".into(),
        remagic_api: 5,
    };
    (verified.catalog, device)
}

#[test]
fn reconciliation_distinguishes_update_configuration_and_installed() {
    let (catalog, device) = fixture();
    let magicpaper = AppIdV1::new("magicpaper").unwrap();
    let koreader = AppIdV1::new("koreader").unwrap();
    let current_magicpaper = catalog.application(&magicpaper).unwrap().version.clone();
    let current_koreader = catalog.application(&koreader).unwrap().version.clone();

    let update_state = StoreStateV1::reconcile(
        &catalog,
        &device,
        &[
            InstalledAppV1 {
                id: magicpaper.clone(),
                version: Version::parse("0.6.0").unwrap(),
                configuration: ConfigurationStateV1::Required,
            },
            InstalledAppV1 {
                id: koreader.clone(),
                version: Version::parse("2026.3.0-remagic.6").unwrap(),
                configuration: ConfigurationStateV1::NotRequired,
            },
        ],
    )
    .unwrap();
    assert!(matches!(
        update_state.app(&magicpaper).unwrap().status,
        AppStatusV1::UpdateAvailable { .. }
    ));
    assert!(matches!(
        update_state.app(&koreader).unwrap().status,
        AppStatusV1::UpdateAvailable { .. }
    ));

    let current_state = StoreStateV1::reconcile(
        &catalog,
        &device,
        &[InstalledAppV1 {
            id: koreader.clone(),
            version: current_koreader,
            configuration: ConfigurationStateV1::NotRequired,
        }],
    )
    .unwrap();
    assert!(matches!(
        current_state.app(&koreader).unwrap().status,
        AppStatusV1::Installed { .. }
    ));

    let configuration_state = StoreStateV1::reconcile(
        &catalog,
        &device,
        &[InstalledAppV1 {
            id: magicpaper.clone(),
            version: current_magicpaper,
            configuration: ConfigurationStateV1::Required,
        }],
    )
    .unwrap();
    assert!(matches!(
        configuration_state.app(&magicpaper).unwrap().status,
        AppStatusV1::NeedsConfiguration { .. }
    ));
}

#[test]
fn progress_disables_actions_and_exposes_a_progress_bar() {
    let (catalog, device) = fixture();
    let magicpaper = AppIdV1::new("magicpaper").unwrap();
    let mut state = StoreStateV1::reconcile(&catalog, &device, &[]).unwrap();
    state
        .apply_progress(PackageProgressV1 {
            app_id: magicpaper.clone(),
            phase: PackagePhaseV1::Downloading,
            completed: 42,
            total: 100,
        })
        .unwrap();

    let page = StoreUiV1::build(&state, StoreScreenV1::Progress { app_id: magicpaper }).unwrap();
    let card = &page.cards[0];
    assert!(!card.enabled);
    assert_eq!(card.action, PrimaryActionV1::None);
    assert_eq!(card.progress.as_ref().unwrap().fraction, Some(0.42));
    assert!(StoreUiV1::render_text(&page).contains("42%"));
}

#[test]
fn successful_magicpaper_install_becomes_needs_configuration() {
    let (catalog, device) = fixture();
    let magicpaper = AppIdV1::new("magicpaper").unwrap();
    let mut state = StoreStateV1::reconcile(&catalog, &device, &[]).unwrap();
    state
        .mark_installed(&magicpaper, ConfigurationStateV1::Required)
        .unwrap();
    let page = StoreUiV1::build(&state, StoreScreenV1::Detail { app_id: magicpaper }).unwrap();
    assert!(matches!(
        page.cards[0].action,
        PrimaryActionV1::Configure { .. }
    ));
    assert_eq!(page.cards[0].status_label, "需要配置");
}

#[test]
fn progress_may_not_move_backwards() {
    let (catalog, device) = fixture();
    let magicpaper = AppIdV1::new("magicpaper").unwrap();
    let mut state = StoreStateV1::reconcile(&catalog, &device, &[]).unwrap();
    for phase in [PackagePhaseV1::Downloading, PackagePhaseV1::Verifying] {
        state
            .apply_progress(PackageProgressV1 {
                app_id: magicpaper.clone(),
                phase,
                completed: 1,
                total: 1,
            })
            .unwrap();
    }
    assert!(state
        .apply_progress(PackageProgressV1 {
            app_id: magicpaper,
            phase: PackagePhaseV1::Downloading,
            completed: 1,
            total: 1,
        })
        .is_err());
}

#[test]
fn rendered_store_never_exposes_internal_package_names() {
    let (catalog, device) = fixture();
    let state = StoreStateV1::reconcile(&catalog, &device, &[]).unwrap();
    let page = StoreUiV1::build(&state, StoreScreenV1::Catalog).unwrap();
    let rendered = StoreUiV1::render_text(&page);
    assert!(rendered.contains("KOReader"));
    assert!(!rendered.contains("KOReader for ReMagic"));
    assert!(!rendered.contains("koreader-for-remagic"));
    assert!(rendered.contains("文件传输"));
    assert!(!rendered.contains("remagic-upload"));
}
