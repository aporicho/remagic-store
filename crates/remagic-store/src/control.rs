use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_SOCKET: &str = "/run/remagic/control.sock";
const MAX_FRAME: usize = 64 * 1024;

pub(crate) fn install(bundle: &Path, upgrade: Option<&str>) -> Result<String, String> {
    let intent = match upgrade {
        Some(app_id) => json!({
            "intent": "upgrade",
            "app_id": app_id,
            "bundle": bundle,
        }),
        None => json!({"intent": "install", "bundle": bundle}),
    };
    request(intent)
}

pub(crate) fn uninstall(app_id: &str, purge: bool) -> Result<String, String> {
    request(json!({
        "intent": "uninstall",
        "app_id": app_id,
        "purge": purge,
    }))
}

pub(crate) fn rollback(app_id: &str, version: Option<&str>) -> Result<String, String> {
    request(json!({
        "intent": "rollback",
        "app_id": app_id,
        "version": version,
    }))
}

fn request(intent: Value) -> Result<String, String> {
    let socket = std::env::var("REMAGIC_CONTROL_SOCKET").unwrap_or_else(|_| DEFAULT_SOCKET.into());
    let mut stream = UnixStream::connect(&socket)
        .map_err(|error| format!("cannot connect to ReMagic at {socket}: {error}"))?;
    let request_id = format!("store-{}-{}", std::process::id(), unix_now_millis());
    let request = json!({
        "protocol": 2,
        "request_id": request_id,
        "body": intent,
    });
    write_frame(
        &mut stream,
        &serde_json::to_vec(&request).map_err(|error| error.to_string())?,
    )?;
    let value: Value = serde_json::from_slice(&read_frame(&mut stream)?)
        .map_err(|error| format!("invalid ReMagic response: {error}"))?;
    if value.get("request_id").and_then(Value::as_str) != Some(request_id.as_str()) {
        return Err("ReMagic response request id mismatch".into());
    }
    let body = value
        .get("body")
        .ok_or_else(|| "ReMagic response has no body".to_owned())?;
    match body.get("result").and_then(Value::as_str) {
        Some("package_output") if body.get("success").and_then(Value::as_bool) == Some(true) => {
            Ok(body
                .get("output")
                .and_then(Value::as_str)
                .unwrap_or("package operation completed")
                .to_owned())
        }
        Some("error") => Err(body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("ReMagic rejected package operation")
            .to_owned()),
        other => Err(format!("unexpected ReMagic package response: {other:?}")),
    }
}

fn write_frame(stream: &mut UnixStream, bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(format!("invalid request frame length {}", bytes.len()));
    }
    stream
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .and_then(|_| stream.write_all(bytes))
        .and_then(|_| stream.flush())
        .map_err(|error| format!("cannot send ReMagic request: {error}"))
}

fn read_frame(stream: &mut UnixStream) -> Result<Vec<u8>, String> {
    let mut length = [0_u8; 4];
    stream
        .read_exact(&mut length)
        .map_err(|error| format!("cannot read ReMagic reply length: {error}"))?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(format!("invalid ReMagic reply length {length}"));
    }
    let mut bytes = vec![0; length];
    stream
        .read_exact(&mut bytes)
        .map_err(|error| format!("cannot read ReMagic reply: {error}"))?;
    Ok(bytes)
}

fn unix_now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_is_big_endian_and_bounded() {
        let (mut writer, mut reader) = UnixStream::pair().unwrap();
        write_frame(&mut writer, b"{}").unwrap();
        assert_eq!(read_frame(&mut reader).unwrap(), b"{}");
        assert!(write_frame(&mut writer, &vec![0; MAX_FRAME + 1]).is_err());
    }
}
