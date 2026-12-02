use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::time::{Instant, sleep, sleep_until};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::{Context, SignIn, interrupted, unavailable};
use crate::client::ClientError;

pub(super) const MAX_SECRET_BYTES: u64 = 16 * 1024;
const SERVICE: &str = "gremlet-member-cli";

pub(super) trait SecretStore {
    fn get(&self, context: &Context) -> Result<Option<SignIn>, ClientError>;
    fn set(&self, context: &Context, value: &SignIn) -> Result<(), ClientError>;
    fn remove(&self, context: &Context) -> Result<(), ClientError>;
}

pub(super) struct Keychain;

impl SecretStore for Keychain {
    fn get(&self, context: &Context) -> Result<Option<SignIn>, ClientError> {
        self.read(&account(context))?
            .map(|bytes| {
                serde_json::from_slice(&bytes)
                    .map_err(|_| unavailable("saved sign-in is invalid; run gremlet login again"))
            })
            .transpose()
    }

    fn set(&self, context: &Context, value: &SignIn) -> Result<(), ClientError> {
        let bytes = Zeroizing::new(serde_json::to_vec(value).map_err(|_| keychain_error())?);
        self.write(&account(context), &bytes)
    }

    fn remove(&self, context: &Context) -> Result<(), ClientError> {
        self.delete(&account(context))
    }
}

fn account(context: &Context) -> String {
    format!("{}|{}", context.instance, context.organization)
}

fn keychain_error() -> ClientError {
    unavailable("credential store is unavailable; unlock it or use a private --token-file")
}

#[cfg(target_os = "macos")]
impl Keychain {
    fn read(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, ClientError> {
        match security_framework::passwords::get_generic_password(SERVICE, account) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == -25300 => Ok(None),
            Err(_) => Err(keychain_error()),
        }
    }

    fn write(&self, account: &str, bytes: &[u8]) -> Result<(), ClientError> {
        security_framework::passwords::set_generic_password(SERVICE, account, bytes)
            .map_err(|_| keychain_error())
    }

    fn delete(&self, account: &str) -> Result<(), ClientError> {
        match security_framework::passwords::delete_generic_password(SERVICE, account) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == -25300 => Ok(()),
            Err(_) => Err(keychain_error()),
        }
    }
}

#[cfg(target_os = "linux")]
impl Keychain {
    fn command(action: &str, account: &str) -> std::process::Command {
        let mut command = std::process::Command::new("secret-tool");
        command.arg(action);
        if action == "store" {
            command.arg("--label=Gremlet CLI sign-in");
        }
        command.args(["service", SERVICE, "account", account]);
        command
    }

    fn read(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, ClientError> {
        let output = Self::command("lookup", account)
            .output()
            .map_err(|_| keychain_error())?;
        let bytes = Zeroizing::new(output.stdout);
        if output.status.success() {
            Ok(Some(bytes))
        } else if output.status.code() == Some(1) && output.stderr.is_empty() {
            Ok(None)
        } else {
            Err(keychain_error())
        }
    }

    fn write(&self, account: &str, bytes: &[u8]) -> Result<(), ClientError> {
        use std::io::Write as _;
        use std::process::Stdio;

        let mut child = Self::command("store", account)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| keychain_error())?;
        let written = child
            .stdin
            .take()
            .ok_or_else(keychain_error)?
            .write_all(bytes);
        let status = child.wait().map_err(|_| keychain_error())?;
        written.map_err(|_| keychain_error())?;
        status.success().then_some(()).ok_or_else(keychain_error)
    }

    fn delete(&self, account: &str) -> Result<(), ClientError> {
        let output = Self::command("clear", account)
            .output()
            .map_err(|_| keychain_error())?;
        if output.status.success() || output.status.code() == Some(1) && output.stderr.is_empty() {
            Ok(())
        } else {
            Err(keychain_error())
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl Keychain {
    fn read(&self, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>, ClientError> {
        Err(keychain_error())
    }
    fn write(&self, _: &str, _: &[u8]) -> Result<(), ClientError> {
        Err(keychain_error())
    }
    fn delete(&self, _: &str) -> Result<(), ClientError> {
        Err(keychain_error())
    }
}

pub(super) fn directory() -> Result<PathBuf, ClientError> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .filter(|path| path.is_absolute())
        .ok_or_else(|| unavailable("cannot locate the CLI configuration directory"))?;
    Ok(config.join("gremlet").join("member"))
}

pub(super) fn context(dir: &Path) -> Result<Option<Context>, ClientError> {
    match fs::read(dir.join("context.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| unavailable("saved CLI context is invalid; run gremlet login again")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(unavailable("cannot read the CLI context")),
    }
}

pub(super) fn set_context(dir: &Path, context: &Context) -> Result<(), ClientError> {
    let temporary = dir.join(format!("context-{}.tmp", uuid::Uuid::now_v7()));
    let stored = (|| -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temporary)?;
        serde_json::to_writer(&mut file, context)?;
        file.sync_all()?;
        fs::rename(&temporary, dir.join("context.json"))
    })();
    if stored.is_err() {
        let _ = fs::remove_file(temporary);
    }
    stored.map_err(|_| unavailable("cannot save the CLI context"))
}

pub(super) fn clear_context(dir: &Path) -> Result<(), ClientError> {
    match fs::remove_file(dir.join("context.json")) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(unavailable("cannot clear the CLI context")),
    }
}

pub(super) async fn lock(dir: &Path, stop: &CancellationToken) -> Result<File, ClientError> {
    let error = |_| unavailable("cannot lock the CLI credential store");
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(error)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("context.lock"))
        .map_err(error)?;
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::Error(_)) => {
                return Err(unavailable("cannot lock the CLI credential store"));
            }
            Err(fs::TryLockError::WouldBlock) => {}
        }
        tokio::select! {
            biased;
            () = stop.cancelled() => return Err(interrupted()),
            () = sleep_until(deadline) => {
                return Err(unavailable("another CLI command is updating the sign-in; retry shortly"));
            }
            () = sleep(Duration::from_millis(25)) => {}
        }
    }
}

#[cfg(unix)]
pub(super) fn private_file(path: &Path) -> Result<Zeroizing<String>, ClientError> {
    use rustix::fs::{Mode, OFlags, open};
    use std::os::unix::fs::MetadataExt;

    let error = || ClientError::usage("use a regular token file you own, readable only by you");
    let file = File::from(
        open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| error())?,
    );
    let metadata = file.metadata().map_err(|_| error())?;
    if !metadata.is_file()
        || metadata.mode() & 0o077 != 0
        || metadata.uid() != rustix::process::geteuid().as_raw()
    {
        return Err(error());
    }
    read_token(file)
}

#[cfg(not(unix))]
pub(super) fn private_file(_path: &Path) -> Result<Zeroizing<String>, ClientError> {
    Err(ClientError::usage(
        "private token files are supported on Unix",
    ))
}

pub(super) fn read_token(input: impl Read) -> Result<Zeroizing<String>, ClientError> {
    let mut bytes = Zeroizing::new(String::new());
    input
        .take(MAX_SECRET_BYTES + 1)
        .read_to_string(&mut bytes)
        .map_err(|_| ClientError::usage("cannot read the token"))?;
    if bytes.len() as u64 > MAX_SECRET_BYTES {
        return Err(ClientError::usage("the token is too long"));
    }
    let len = bytes.trim_end_matches(['\r', '\n']).len();
    bytes.truncate(len);
    Ok(bytes)
}
