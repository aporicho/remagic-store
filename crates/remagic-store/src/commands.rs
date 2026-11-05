use crate::{control, repository::CatalogRepository};
use remagic_store_core::{
    AppIdV1, ConfigurationStateV1, DeviceContextV1, DeviceKindV1, InstalledAppV1, StoreScreenV1,
    StoreStateV1, StoreUiV1, TrustedKeysV1, VerifiedCatalogV1,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_REMAGIC_API: u32 = 6;

pub(crate) enum Command {
    Demo(DeviceKindV1),
    Verify(PathBuf, PathBuf, PathBuf),
    Catalog(DeviceContextV1),
    Install {
        app_id: String,
        device: DeviceContextV1,
        upgrade: bool,
    },
    Uninstall {
        app_id: String,
        purge: bool,
    },
    Rollback {
        app_id: String,
        version: Option<String>,
    },
}

impl Command {
    pub(crate) fn parse(arguments: Vec<String>) -> Result<Self, String> {
        match arguments.first().map(String::as_str) {
            None | Some("demo") if arguments.len() <= 2 => Ok(Self::Demo(parse_device(
                arguments
                    .get(1)
                    .map(String::as_str)
                    .unwrap_or("paper_pro_move"),
            )?)),
            Some("verify") if arguments.len() == 4 => Ok(Self::Verify(
                arguments[1].clone().into(),
                arguments[2].clone().into(),
                arguments[3].clone().into(),
            )),
            Some("catalog") if (3..=4).contains(&arguments.len()) => {
                Ok(Self::Catalog(device_context(
                    &arguments[1],
                    &arguments[2],
                    arguments.get(3).map(String::as_str),
                )?))
            }
            Some("install" | "upgrade") if (4..=5).contains(&arguments.len()) => {
                Ok(Self::Install {
                    app_id: arguments[1].clone(),
                    device: device_context(
                        &arguments[2],
                        &arguments[3],
                        arguments.get(4).map(String::as_str),
                    )?,
                    upgrade: arguments[0] == "upgrade",
                })
            }
            Some("uninstall") if (2..=3).contains(&arguments.len()) => Ok(Self::Uninstall {
                app_id: arguments[1].clone(),
                purge: arguments.get(2).is_some_and(|value| value == "--purge"),
            }),
            Some("rollback") if (2..=3).contains(&arguments.len()) => Ok(Self::Rollback {
                app_id: arguments[1].clone(),
                version: arguments.get(2).cloned(),
            }),
            _ => Err(usage().into()),
        }
    }
}

pub(crate) fn run(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Command::Demo(device) => demo(device),
        Command::Verify(catalog, signature, keys) => verify(&catalog, &signature, &keys),
        Command::Catalog(device) => {
            let catalog = CatalogRepository::from_environment().load()?;
            let installed = installed_apps();
            let state = StoreStateV1::reconcile(&catalog, &device, &installed)?;
            println!("{}", serde_json::to_string_pretty(&state)?);
            Ok(())
        }
        Command::Install {
            app_id,
            device,
            upgrade,
        } => {
            let repository = CatalogRepository::from_environment();
            let selected = repository.select(&app_id, &device)?;
            let bundle = repository.download(&selected)?;
            let output = control::install(&bundle, upgrade.then_some(app_id.as_str()))?;
            println!("{output}");
            Ok(())
        }
        Command::Uninstall { app_id, purge } => {
            let catalog = CatalogRepository::from_environment().load()?;
            let parsed = AppIdV1::new(app_id.clone())?;
            catalog
                .application(&parsed)
                .ok_or_else(|| format!("application is not in the signed catalog: {app_id}"))?;
            println!("{}", control::uninstall(&app_id, purge)?);
            Ok(())
        }
        Command::Rollback { app_id, version } => {
            println!("{}", control::rollback(&app_id, version.as_deref())?);
            Ok(())
        }
    }
}

fn installed_apps() -> Vec<InstalledAppV1> {
    let root = std::env::var_os("REMAGIC_MANIFEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/root/.local/share/remagic/apps.d"));
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .filter_map(|text| {
            let id = manifest_value(&text, "id")?;
            let version = manifest_value(&text, "version")?;
            Some(InstalledAppV1 {
                id: AppIdV1::new(id).ok()?,
                version: semver::Version::parse(&version).ok()?,
                configuration: ConfigurationStateV1::NotRequired,
            })
        })
        .collect()
}

fn manifest_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().trim_matches('"').to_owned())
    })
}

fn demo(device: DeviceKindV1) -> Result<(), Box<dyn std::error::Error>> {
    const CATALOG: &[u8] = include_bytes!("../../../catalog/catalog-v1.json");
    const SIGNATURE: &[u8] = include_bytes!("../../../catalog/catalog-v1.sig.json");
    const KEYS: &[u8] = include_bytes!("../../../catalog/trusted-keys.json");
    let keys: TrustedKeysV1 = serde_json::from_slice(KEYS)?;
    let verified = VerifiedCatalogV1::verify(CATALOG, SIGNATURE, &keys, unix_now())?;
    let context = DeviceContextV1 {
        device,
        os_version: "3.27.0.0".into(),
        remagic_api: current_remagic_api(),
    };
    let state = StoreStateV1::reconcile(&verified.catalog, &context, &[])?;
    let page = StoreUiV1::build(&state, StoreScreenV1::Catalog)?;
    println!("{}", StoreUiV1::render_text(&page));
    Ok(())
}

fn verify(
    catalog_path: &Path,
    signature_path: &Path,
    keys_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let catalog = fs::read(catalog_path)?;
    let signature = fs::read(signature_path)?;
    let keys: TrustedKeysV1 = serde_json::from_slice(&fs::read(keys_path)?)?;
    let verified = VerifiedCatalogV1::verify(&catalog, &signature, &keys, unix_now())?;
    println!(
        "verified catalog revision {} with {} ({})",
        verified.catalog.revision, verified.key_id, verified.digest
    );
    Ok(())
}

fn device_context(
    product: &str,
    os_version: &str,
    api: Option<&str>,
) -> Result<DeviceContextV1, String> {
    if os_version.trim().is_empty() {
        return Err("OS version is empty".into());
    }
    let remagic_api = api
        .map(|value| value.parse::<u32>().map_err(|_| "ReMagic API is invalid"))
        .transpose()?
        .unwrap_or_else(current_remagic_api);
    Ok(DeviceContextV1 {
        device: parse_device(product)?,
        os_version: os_version.into(),
        remagic_api,
    })
}

fn parse_device(value: &str) -> Result<DeviceKindV1, String> {
    match value {
        "paper_pro" | "ferrari" => Ok(DeviceKindV1::PaperPro),
        "paper_pro_move" | "chiappa" => Ok(DeviceKindV1::PaperProMove),
        other => Err(format!("unsupported device: {other}")),
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn usage() -> &'static str {
    "usage: remagic-store [demo [DEVICE] | verify CATALOG SIGNATURE KEYS | catalog DEVICE OS [API] | install APP DEVICE OS [API] | upgrade APP DEVICE OS [API] | uninstall APP [--purge] | rollback APP [VERSION]]"
}

fn current_remagic_api() -> u32 {
    std::env::var("REMAGIC_API_VERSION")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_REMAGIC_API)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_parser_keeps_display_and_package_names_separate() {
        let Command::Install { app_id, .. } = Command::parse(vec![
            "install".into(),
            "koreader".into(),
            "paper_pro".into(),
            "3.27.0.0".into(),
        ])
        .unwrap() else {
            panic!("wrong command");
        };
        assert_eq!(app_id, "koreader");
    }
}
