use remagic_store_core::{
    AppIdV1, ArtifactV1, CatalogV1, CompatibilityReportV1, DeviceContextV1, TrustedKeysV1,
    VerifiedCatalogV1,
};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_CATALOG_BASE: &str =
    "https://github.com/aporicho/remagic-store/releases/latest/download";
const TRUSTED_KEYS: &[u8] = include_bytes!("../../../catalog/trusted-keys.json");

pub(crate) struct CatalogRepository {
    cache_root: PathBuf,
    state_root: PathBuf,
}

pub(crate) struct SelectedArtifact {
    pub app_id: AppIdV1,
    pub version: String,
    pub artifact: ArtifactV1,
}

#[derive(Debug, Eq, PartialEq)]
struct AcceptedCatalogState {
    revision: u64,
    digest: Option<String>,
}

impl CatalogRepository {
    pub(crate) fn from_environment() -> Self {
        Self {
            cache_root: env_path(
                "REMAGIC_STORE_CACHE_ROOT",
                "/home/root/.cache/remagic-store",
            ),
            state_root: env_path(
                "REMAGIC_STORE_STATE_ROOT",
                "/home/root/.local/state/remagic-store",
            ),
        }
    }

    pub(crate) fn load(&self) -> Result<CatalogV1, String> {
        fs::create_dir_all(&self.cache_root).map_err(|error| error.to_string())?;
        fs::create_dir_all(&self.state_root).map_err(|error| error.to_string())?;
        let (catalog_bytes, signature_bytes) = if let Some(directory) =
            std::env::var_os("REMAGIC_STORE_CATALOG_DIR").map(PathBuf::from)
        {
            (
                fs::read(directory.join("catalog-v1.json")).map_err(|error| error.to_string())?,
                fs::read(directory.join("catalog-v1.sig.json"))
                    .map_err(|error| error.to_string())?,
            )
        } else {
            self.refresh_remote().or_else(|remote_error| {
                self.read_cached().map_err(|cache_error| {
                    format!("catalog refresh failed ({remote_error}); cache failed ({cache_error})")
                })
            })?
        };
        self.verify_and_publish(&catalog_bytes, &signature_bytes)
    }

    fn verify_and_publish(
        &self,
        catalog_bytes: &[u8],
        signature_bytes: &[u8],
    ) -> Result<CatalogV1, String> {
        let keys: TrustedKeysV1 =
            serde_json::from_slice(TRUSTED_KEYS).map_err(|error| error.to_string())?;
        let accepted = self.accepted_state()?;
        let verified = VerifiedCatalogV1::verify_with_floor(
            catalog_bytes,
            signature_bytes,
            &keys,
            unix_now(),
            accepted.revision,
        )
        .map_err(|error| error.to_string())?;
        ensure_digest_continuity(&accepted, verified.catalog.revision, &verified.digest)?;
        self.publish_cache(
            catalog_bytes,
            signature_bytes,
            verified.catalog.revision,
            &verified.digest,
        )?;
        Ok(verified.catalog)
    }

    pub(crate) fn select(
        &self,
        app_id: &str,
        device: &DeviceContextV1,
    ) -> Result<SelectedArtifact, String> {
        let catalog = self.load()?;
        let id = AppIdV1::new(app_id).map_err(|error| error.to_string())?;
        let application = catalog
            .application(&id)
            .ok_or_else(|| format!("application is not in the signed catalog: {app_id}"))?;
        let report = CompatibilityReportV1::evaluate(application, device);
        if !report.compatible {
            return Err(format!("application is incompatible: {:?}", report.reasons));
        }
        Ok(SelectedArtifact {
            app_id: id,
            version: application.version.to_string(),
            artifact: report
                .artifact
                .cloned()
                .ok_or_else(|| "signed catalog has no compatible artifact".to_owned())?,
        })
    }

    pub(crate) fn download(&self, selected: &SelectedArtifact) -> Result<PathBuf, String> {
        let downloads = self.cache_root.join("downloads");
        fs::create_dir_all(&downloads).map_err(|error| error.to_string())?;
        let final_path = downloads.join(format!("{}-{}.tar.gz", selected.app_id, selected.version));
        if verify_artifact(&final_path, &selected.artifact).is_ok() {
            return Ok(final_path);
        }
        let temporary = downloads.join(format!(".download-{}", std::process::id()));
        let _ = fs::remove_file(&temporary);
        run_curl(&selected.artifact.url, &temporary, 600)?;
        if let Err(error) = verify_artifact(&temporary, &selected.artifact) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        fs::rename(&temporary, &final_path).map_err(|error| error.to_string())?;
        Ok(final_path)
    }

    fn refresh_remote(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        let base = std::env::var("REMAGIC_STORE_CATALOG_BASE_URL")
            .unwrap_or_else(|_| DEFAULT_CATALOG_BASE.into());
        if !base.starts_with("https://") {
            return Err("catalog base URL must use HTTPS".into());
        }
        let temporary = self
            .cache_root
            .join(format!(".catalog-{}", std::process::id()));
        fs::create_dir_all(&temporary).map_err(|error| error.to_string())?;
        let result = (|| {
            let catalog = temporary.join("catalog");
            let signature = temporary.join("signature");
            run_curl(&format!("{base}/catalog-v1.json"), &catalog, 60)?;
            run_curl(&format!("{base}/catalog-v1.sig.json"), &signature, 60)?;
            for path in [&catalog, &signature] {
                let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
                if size == 0 || size > 4 * 1024 * 1024 {
                    return Err(format!("catalog response has invalid size {size}"));
                }
            }
            Ok((
                fs::read(catalog).map_err(|error| error.to_string())?,
                fs::read(signature).map_err(|error| error.to_string())?,
            ))
        })();
        let _ = fs::remove_dir_all(&temporary);
        result
    }

    fn read_cached(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        Ok((
            fs::read(self.cache_root.join("catalog-v1.json")).map_err(|error| error.to_string())?,
            fs::read(self.cache_root.join("catalog-v1.sig.json"))
                .map_err(|error| error.to_string())?,
        ))
    }

    fn publish_cache(
        &self,
        catalog: &[u8],
        signature: &[u8],
        revision: u64,
        digest: &str,
    ) -> Result<(), String> {
        atomic_write(&self.cache_root.join("catalog-v1.json"), catalog, 0o600)?;
        atomic_write(
            &self.cache_root.join("catalog-v1.sig.json"),
            signature,
            0o600,
        )?;
        // Persist the digest first. A power loss between these two atomic
        // writes fails closed for the old revision, while the newer signed
        // revision can still complete the state transition on the next run.
        atomic_write(
            &self.state_root.join("accepted-digest"),
            format!("{digest}\n").as_bytes(),
            0o600,
        )?;
        atomic_write(
            &self.state_root.join("accepted-revision"),
            format!("{revision}\n").as_bytes(),
            0o600,
        )
    }

    fn accepted_state(&self) -> Result<AcceptedCatalogState, String> {
        let revision = match fs::read_to_string(self.state_root.join("accepted-revision")) {
            Ok(value) => value
                .trim()
                .parse::<u64>()
                .map_err(|_| "accepted catalog revision is invalid".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(error.to_string()),
        }?;
        let digest = match fs::read_to_string(self.state_root.join("accepted-digest")) {
            Ok(value) => {
                let value = value.trim();
                if value.len() != 64
                    || !value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                {
                    return Err("accepted catalog digest is invalid".into());
                }
                Some(value.to_owned())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        Ok(AcceptedCatalogState { revision, digest })
    }
}

fn ensure_digest_continuity(
    accepted: &AcceptedCatalogState,
    revision: u64,
    digest: &str,
) -> Result<(), String> {
    if revision == accepted.revision {
        if let Some(accepted_digest) = &accepted.digest {
            if accepted_digest != digest {
                return Err(format!(
                    "catalog revision {revision} does not match its previously accepted digest"
                ));
            }
        }
    }
    Ok(())
}

fn run_curl(url: &str, output: &Path, timeout_seconds: u64) -> Result<(), String> {
    let curl = Path::new("/home/root/apps/remagic/bin/curl");
    let mut command = if curl.is_file() {
        let mut command = Command::new(curl);
        command.args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--retry",
            "3",
            "--connect-timeout",
            "15",
            "--max-time",
            &timeout_seconds.to_string(),
            "--proto",
            "=https",
            "--tlsv1.2",
            "--output",
        ]);
        command
    } else {
        let mut command = Command::new("/usr/bin/wget");
        command.args(["-q", "-T", &timeout_seconds.to_string(), "-t", "3", "-O"]);
        command
    };
    let status = command
        .arg(output)
        .arg(url)
        .status()
        .map_err(|error| format!("cannot start downloader: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("download failed with {status}"))
    }
}

fn verify_artifact(path: &Path, artifact: &ArtifactV1) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() != artifact.size_bytes {
        return Err("artifact size mismatch".into());
    }
    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    if format!("{:x}", digest.finalize()) != artifact.sha256 {
        return Err("artifact SHA-256 mismatch".into());
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "invalid state path".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = parent.join(format!(".write-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(mode)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(mode))
        .map_err(|error| error.to_string())?;
    fs::rename(&temporary, path).map_err(|error| error.to_string())?;
    fs::File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| error.to_string())
}

fn env_path(key: &str, fallback: &str) -> PathBuf {
    std::env::var_os(key)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(fallback))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_fixture_verifies_and_records_revision() {
        let root = tempfile::tempdir().unwrap();
        let repository = CatalogRepository {
            cache_root: root.path().join("cache"),
            state_root: root.path().join("state"),
        };
        std::env::set_var(
            "REMAGIC_STORE_CATALOG_DIR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog"),
        );
        let catalog = repository.load().unwrap();
        std::env::remove_var("REMAGIC_STORE_CATALOG_DIR");
        let expected_revision = catalog.revision.to_string();
        assert_eq!(
            fs::read_to_string(root.path().join("state/accepted-revision"))
                .unwrap()
                .trim(),
            expected_revision
        );
        let catalog_bytes =
            fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/catalog-v1.json"))
                .unwrap();
        assert_eq!(
            fs::read_to_string(root.path().join("state/accepted-digest"))
                .unwrap()
                .trim(),
            format!("{:x}", Sha256::digest(catalog_bytes))
        );
    }

    #[test]
    fn same_revision_requires_the_previously_accepted_digest() {
        let accepted = AcceptedCatalogState {
            revision: 17,
            digest: Some("a".repeat(64)),
        };
        assert!(ensure_digest_continuity(&accepted, 17, &"a".repeat(64)).is_ok());
        assert_eq!(
            ensure_digest_continuity(&accepted, 17, &"b".repeat(64)).unwrap_err(),
            "catalog revision 17 does not match its previously accepted digest"
        );
        assert!(ensure_digest_continuity(&accepted, 18, &"b".repeat(64)).is_ok());
    }

    #[test]
    fn repository_rejects_changed_bytes_at_the_accepted_revision() {
        let root = tempfile::tempdir().unwrap();
        let repository = CatalogRepository {
            cache_root: root.path().join("cache"),
            state_root: root.path().join("state"),
        };
        fs::create_dir_all(&repository.state_root).unwrap();
        let catalog_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog");
        let catalog_bytes = fs::read(catalog_root.join("catalog-v1.json")).unwrap();
        let catalog: CatalogV1 = serde_json::from_slice(&catalog_bytes).unwrap();
        fs::write(
            repository.state_root.join("accepted-revision"),
            format!("{}\n", catalog.revision),
        )
        .unwrap();
        fs::write(
            repository.state_root.join("accepted-digest"),
            format!("{}\n", "0".repeat(64)),
        )
        .unwrap();
        let error = repository
            .verify_and_publish(
                &catalog_bytes,
                &fs::read(catalog_root.join("catalog-v1.sig.json")).unwrap(),
            )
            .unwrap_err();
        assert_eq!(
            error,
            format!(
                "catalog revision {} does not match its previously accepted digest",
                catalog.revision
            )
        );
        assert!(!repository.cache_root.join("catalog-v1.json").exists());
    }

    #[test]
    fn legacy_revision_without_digest_is_accepted_and_backfilled() {
        let root = tempfile::tempdir().unwrap();
        let repository = CatalogRepository {
            cache_root: root.path().join("cache"),
            state_root: root.path().join("state"),
        };
        fs::create_dir_all(&repository.state_root).unwrap();
        fs::write(repository.state_root.join("accepted-revision"), "17\n").unwrap();

        let accepted = repository.accepted_state().unwrap();
        assert_eq!(
            accepted,
            AcceptedCatalogState {
                revision: 17,
                digest: None
            }
        );
        assert!(ensure_digest_continuity(&accepted, 17, &"c".repeat(64)).is_ok());

        repository
            .publish_cache(b"catalog", b"signature", 17, &"c".repeat(64))
            .unwrap();
        assert_eq!(
            repository.accepted_state().unwrap(),
            AcceptedCatalogState {
                revision: 17,
                digest: Some("c".repeat(64))
            }
        );
    }
}
