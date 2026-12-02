mod store;
#[cfg(test)]
mod tests;

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::{Arg, ArgAction, ArgMatches, Command};
use gremlet_core::id::OrganizationId;
use reqwest::{StatusCode, header};
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, sleep, sleep_until};
use tokio_util::sync::CancellationToken;
use url::Url;
use zeroize::Zeroizing;

use super::{ClientError, Credential, http_builder, instance_origin};
use store::{Keychain, SecretStore};

const CLIENT: &str = "gremlet-cli";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const RELOGIN: &str = "run gremlet login again";
const PAT_PREFIX: &str = "gremlet_pat_";
const ACCESS_PREFIX: &str = "gremlet_oat_";
const REFRESH_PREFIX: &str = "gremlet_ort_";
const DEFAULT_SCOPES: &str = "read issues";
const RATE_LIMIT_ATTEMPTS: u8 = 3;

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct Context {
    instance: String,
    organization: OrganizationId,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SignIn {
    OAuth {
        access: Zeroizing<String>,
        refresh: Zeroizing<String>,
        expires_at: u64,
        authorization_id: String,
    },
    Pat {
        token: Zeroizing<String>,
    },
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: Zeroizing<String>,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Deserialize)]
struct Grant {
    access_token: Zeroizing<String>,
    refresh_token: Zeroizing<String>,
    expires_in: u64,
    token_type: String,
    organization: GrantedOrganization,
    authorization_id: String,
}

#[derive(Deserialize)]
struct GrantedOrganization {
    id: OrganizationId,
}

#[derive(Deserialize)]
struct OAuthProblem {
    error: String,
}

struct OAuth {
    http: reqwest::Client,
    origin: Url,
}

enum TokenReply {
    Grant(Grant),
    Dead,
    Pending,
    SlowDown,
    Limited(Duration),
}

fn unavailable(detail: impl Into<String>) -> ClientError {
    ClientError::new(3, detail)
}

fn interrupted() -> ClientError {
    ClientError::new(130, "sign-in interrupted")
}

pub(super) fn commands(root: Command) -> Command {
    root.subcommand(
        Command::new("login")
            .about("Sign in to a Gremlet instance")
            .arg(Arg::new("origin").value_name("ORIGIN").required(true))
            .arg(Arg::new("org").long("org").value_name("ORG"))
            .arg(
                Arg::new("scope")
                    .long("scope")
                    .value_name("SCOPE")
                    .action(ArgAction::Append)
                    .conflicts_with("token-stdin")
                    .help("Request this scope (repeatable; defaults to read and issues)"),
            )
            .arg(
                Arg::new("no-browser")
                    .long("no-browser")
                    .action(ArgAction::SetTrue)
                    .help("Print the address and code without opening a browser"),
            )
            .arg(
                Arg::new("token-stdin")
                    .long("token-stdin")
                    .action(ArgAction::SetTrue)
                    .requires("org")
                    .help("Import a personal access token into the system credential store"),
            ),
    )
    .subcommand(super::context(
        Command::new("logout").about("Remove a saved member sign-in from this device"),
    ))
}

pub(super) async fn account_command(
    command: &str,
    args: &ArgMatches,
    stderr: &mut dyn Write,
    stop: &CancellationToken,
) -> Result<(), ClientError> {
    let dir = store::directory()?;
    if command == "logout" {
        return progress(stderr, logout(&Keychain, &dir, args, stop).await?);
    }
    let origin = instance_origin(args.get_one::<String>("origin").expect("required origin"))?;
    let expected = organization(args)?;
    let oauth = OAuth::new(origin)?;
    let (context, sign_in) = if args.get_flag("token-stdin") {
        let org = expected.expect("the PAT import requires an organization");
        let token = store::read_token(io::stdin().lock())?;
        validate_token(&token, PAT_PREFIX, org)?;
        let context = oauth.context(org);
        let client = super::Client::new(context.credential(&token))?;
        super::Client::request(
            client
                .http
                .get(client.origin.join("/v1/session").expect("absolute path"))
                .timeout(Duration::from_secs(30)),
        )
        .await
        .map_err(|error| {
            unavailable(match error.exit {
                4 => "the personal access token is not allowed to use the member API",
                _ => "could not verify the personal access token",
            })
        })?;
        (context, SignIn::Pat { token })
    } else {
        let scopes = scopes(args)?;
        let grant = oauth
            .device_login(&scopes, args.get_flag("no-browser"), stderr, stop)
            .await?;
        let context = oauth.context(grant.organization.id);
        if expected.is_some_and(|org| org != context.organization) {
            oauth.revoke(&grant.refresh_token).await;
            return Err(unavailable(format!(
                "the browser approved another organization; {RELOGIN}"
            )));
        }
        let sign_in = grant.sign_in()?;
        (context, sign_in)
    };
    let saved = async {
        let _lock = store::lock(&dir, stop).await?;
        Keychain.set(&context, &sign_in)?;
        store::set_context(&dir, &context).inspect_err(|_| {
            let _ = Keychain.remove(&context);
        })
    }
    .await;
    if let Err(error) = saved {
        if let SignIn::OAuth { refresh, .. } = &sign_in {
            oauth.revoke(refresh).await;
        }
        return Err(error);
    }
    progress(stderr, &format!("Signed in to {}.", context.organization))
}

async fn logout(
    keys: &dyn SecretStore,
    dir: &Path,
    args: &ArgMatches,
    stop: &CancellationToken,
) -> Result<&'static str, ClientError> {
    let _lock = store::lock(dir, stop).await?;
    let active = store::context(dir)?;
    let Some(context) = selected(args, active.as_ref())? else {
        return Ok("Local sign-in removed.");
    };
    let confirmed = match keys.get(&context) {
        Ok(Some(SignIn::OAuth { refresh, .. })) => {
            if let Ok(oauth) = instance_origin(&context.instance).and_then(OAuth::new)
                && validate_token(&refresh, REFRESH_PREFIX, context.organization).is_ok()
            {
                oauth.revoke(&refresh).await
            } else {
                false
            }
        }
        Ok(_) => true,
        Err(_) => false,
    };
    keys.remove(&context)?;
    if active.as_ref() == Some(&context) {
        store::clear_context(dir)?;
    }
    Ok(if confirmed {
        "Local sign-in removed."
    } else {
        "Local sign-in removed. Could not confirm revocation; end the sign-in in Settings."
    })
}

pub(super) async fn credential(
    args: &ArgMatches,
    stop: &CancellationToken,
) -> Result<Option<Credential>, ClientError> {
    let token_file = args
        .get_one::<String>("token-file")
        .map(std::ffi::OsString::from)
        .or_else(|| env::var_os("GREMLET_TOKEN_FILE"));
    if let Some(file) = token_file {
        let context = selected(args, None)?.ok_or_else(|| {
            ClientError::usage("--token-file requires an explicit --instance and --org")
        })?;
        let token = store::private_file(Path::new(&file))?;
        validate_token(&token, PAT_PREFIX, context.organization)?;
        return Ok(Some(context.credential(&token)));
    }
    let dir = store::directory()?;
    let active = store::context(&dir)?;
    let Some(context) = selected(args, active.as_ref())? else {
        return Ok(None);
    };
    stored_credential(&Keychain, &dir, &context, stop)
        .await
        .map(Some)
}

async fn stored_credential(
    keys: &dyn SecretStore,
    dir: &Path,
    context: &Context,
    stop: &CancellationToken,
) -> Result<Credential, ClientError> {
    let _lock = store::lock(dir, stop).await?;
    let Some(sign_in) = keys.get(context)? else {
        return Err(unavailable(format!("there is no saved sign-in; {RELOGIN}")));
    };
    match sign_in {
        SignIn::Pat { token } => {
            validate_token(&token, PAT_PREFIX, context.organization)?;
            Ok(context.credential(&token))
        }
        SignIn::OAuth {
            access,
            expires_at,
            refresh,
            authorization_id,
        } => {
            validate_token(&access, ACCESS_PREFIX, context.organization)?;
            if expires_at > epoch()?.saturating_add(30) {
                return Ok(context.credential(&access));
            }
            validate_token(&refresh, REFRESH_PREFIX, context.organization)?;
            let oauth = OAuth::new(instance_origin(&context.instance)?)?;
            let Some(new) = oauth.refresh(&refresh, stop).await? else {
                keys.remove(context)?;
                return Err(unavailable(format!(
                    "the saved sign-in has ended; {RELOGIN}"
                )));
            };
            if new.organization.id != context.organization
                || new.authorization_id != authorization_id
            {
                return Err(unavailable(format!(
                    "the credential changed context; {RELOGIN}"
                )));
            }
            let new = new.sign_in()?;
            keys.set(context, &new)?;
            let SignIn::OAuth { access, .. } = new else {
                unreachable!()
            };
            Ok(context.credential(&access))
        }
    }
}

impl Context {
    fn credential(&self, token: &str) -> Credential {
        Credential::new(
            self.instance.clone(),
            self.organization.to_string(),
            token.to_owned(),
        )
    }
}

fn selected(args: &ArgMatches, active: Option<&Context>) -> Result<Option<Context>, ClientError> {
    let instance = args
        .get_one::<String>("instance")
        .map(|raw| instance_origin(raw))
        .transpose()?;
    let organization = organization(args)?;
    if let (Some(instance), Some(organization)) = (&instance, organization) {
        return Ok(Some(Context {
            instance: instance.to_string(),
            organization,
        }));
    }
    let Some(active) = active else {
        return if instance.is_none() && organization.is_none() {
            Ok(None)
        } else {
            Err(ClientError::usage("provide both --instance and --org"))
        };
    };
    let origin = instance_origin(&active.instance)?;
    if instance.as_ref().is_some_and(|url| *url != origin) {
        return Err(ClientError::usage("provide --org when changing --instance"));
    }
    Ok(Some(Context {
        instance: origin.to_string(),
        organization: organization.unwrap_or(active.organization),
    }))
}

fn organization(args: &ArgMatches) -> Result<Option<OrganizationId>, ClientError> {
    args.get_one::<String>("org")
        .map(|raw| {
            raw.parse()
                .map_err(|_| ClientError::usage("--org must be an organization ID"))
        })
        .transpose()
}

fn validate_token(
    token: &str,
    prefix: &str,
    organization: OrganizationId,
) -> Result<(), ClientError> {
    let valid = token
        .strip_prefix(prefix)
        .and_then(|rest| rest.split_once('_'))
        .is_some_and(|(org, secret)| {
            org == organization.uuid().simple().to_string()
                && !secret.is_empty()
                && secret
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        });
    valid
        .then_some(())
        .ok_or_else(|| unavailable("invalid credential for the selected organization"))
}

fn scopes(args: &ArgMatches) -> Result<String, ClientError> {
    let Some(scopes) = args.get_many::<String>("scope") else {
        return Ok(DEFAULT_SCOPES.to_owned());
    };
    let mut names = Vec::new();
    for scope in scopes {
        if scope.is_empty()
            || !scope
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(ClientError::usage(
                "pass each scope with its own --scope flag",
            ));
        }
        if !names.contains(&scope.as_str()) {
            names.push(scope.as_str());
        }
    }
    Ok(names.join(" "))
}

fn epoch() -> Result<u64, ClientError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|_| ClientError::protocol("the system clock is not valid"))
}

fn progress(output: &mut dyn Write, message: &str) -> Result<(), ClientError> {
    writeln!(output, "{message}")
        .and_then(|()| output.flush())
        .map_err(|_| ClientError::protocol("cannot write sign-in instructions"))
}

impl Grant {
    fn sign_in(self) -> Result<SignIn, ClientError> {
        if !self.token_type.eq_ignore_ascii_case("bearer") || self.expires_in == 0 {
            return Err(ClientError::protocol(
                "the server returned an invalid sign-in",
            ));
        }
        validate_token(&self.access_token, ACCESS_PREFIX, self.organization.id)?;
        validate_token(&self.refresh_token, REFRESH_PREFIX, self.organization.id)?;
        Ok(SignIn::OAuth {
            access: self.access_token,
            refresh: self.refresh_token,
            expires_at: epoch()?.saturating_add(self.expires_in.min(3600)),
            authorization_id: self.authorization_id,
        })
    }
}

impl OAuth {
    fn new(origin: Url) -> Result<Self, ClientError> {
        let http = http_builder()?
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(ClientError::transport)?;
        Ok(Self { origin, http })
    }

    fn context(&self, organization: OrganizationId) -> Context {
        Context {
            instance: self.origin.to_string(),
            organization,
        }
    }

    async fn post(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<reqwest::Response, ClientError> {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.extend_pairs(fields.iter().copied());
        self.http
            .post(self.origin.join(path).expect("absolute path"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form.finish())
            .send()
            .await
            .map_err(|_| ClientError::protocol("could not reach the instance sign-in endpoint"))
    }

    async fn device_login(
        &self,
        scopes: &str,
        no_browser: bool,
        stderr: &mut dyn Write,
        stop: &CancellationToken,
    ) -> Result<Grant, ClientError> {
        let started = Instant::now();
        let form = [("client_id", CLIENT), ("scope", scopes)];
        let response = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(interrupted()),
            result = self.post("/oauth/device_authorization", &form) => result?,
        };
        if !response.status().is_success() {
            return Err(ClientError::protocol(
                if response.status() == StatusCode::TOO_MANY_REQUESTS {
                    "too many device sign-ins; try again later"
                } else {
                    "the instance refused to start device sign-in"
                },
            ));
        }
        let code: DeviceCode = response.json().await.map_err(|_| {
            ClientError::protocol("the instance returned invalid device sign-in details")
        })?;
        let verification = Url::parse(&code.verification_uri).map_err(|_| {
            ClientError::protocol("the instance returned an invalid verification address")
        })?;
        if verification.origin() != self.origin.origin()
            || verification.path() != "/device"
            || !verification.username().is_empty()
            || verification.password().is_some()
            || verification.query().is_some()
            || verification.fragment().is_some()
            || !valid_user_code(&code.user_code)
        {
            return Err(ClientError::protocol(
                "the instance returned unsafe device sign-in details",
            ));
        }
        progress(
            stderr,
            &format!("Open {verification} and enter code {}.", code.user_code),
        )?;
        if !no_browser {
            open_browser(&verification);
        }
        self.exchange(
            &[
                ("grant_type", DEVICE_GRANT),
                ("client_id", CLIENT),
                ("device_code", &code.device_code),
            ],
            Duration::from_secs(code.interval.max(1)),
            started + Duration::from_secs(code.expires_in.min(600)),
            stop,
        )
        .await?
        .ok_or_else(|| unavailable(format!("the code is no longer usable; {RELOGIN}")))
    }

    async fn refresh(
        &self,
        refresh: &str,
        stop: &CancellationToken,
    ) -> Result<Option<Grant>, ClientError> {
        self.exchange(
            &[
                ("grant_type", "refresh_token"),
                ("client_id", CLIENT),
                ("refresh_token", refresh),
            ],
            Duration::ZERO,
            Instant::now() + Duration::from_secs(60),
            stop,
        )
        .await
    }

    async fn exchange(
        &self,
        fields: &[(&str, &str)],
        mut interval: Duration,
        deadline: Instant,
        stop: &CancellationToken,
    ) -> Result<Option<Grant>, ClientError> {
        let device = !interval.is_zero();
        let expired = || {
            unavailable(format!(
                "{}; {RELOGIN}",
                if device {
                    "the device code expired"
                } else {
                    "the sign-in could not be refreshed"
                }
            ))
        };
        let mut delay = interval;
        let mut limited = 0;
        loop {
            tokio::select! {
                biased;
                () = stop.cancelled() => return Err(interrupted()),
                () = sleep_until(deadline) => return Err(expired()),
                () = sleep(delay) => {}
            }
            let reply = tokio::select! {
                biased;
                () = stop.cancelled() => return Err(interrupted()),
                () = sleep_until(deadline) => return Err(expired()),
                reply = self.token(fields) => reply?,
            };
            delay = match reply {
                TokenReply::Grant(grant) => return Ok(Some(grant)),
                TokenReply::Dead => return Ok(None),
                TokenReply::Pending if device => {
                    limited = 0;
                    interval
                }
                TokenReply::SlowDown if device => {
                    limited = 0;
                    interval = interval.saturating_add(Duration::from_secs(5));
                    interval
                }
                TokenReply::Limited(retry_after) => {
                    limited += 1;
                    if limited >= RATE_LIMIT_ATTEMPTS {
                        return Err(unavailable(format!(
                            "the sign-in endpoint is rate-limited; {RELOGIN}"
                        )));
                    }
                    retry_after.max(interval)
                }
                _ => return Err(expired()),
            };
        }
    }

    async fn token(&self, fields: &[(&str, &str)]) -> Result<TokenReply, ClientError> {
        let response = self.post("/oauth/token", fields).await?;
        if response.status().is_success() {
            return response
                .json()
                .await
                .map(TokenReply::Grant)
                .map_err(|_| ClientError::protocol("the instance returned an invalid sign-in"));
        }
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            let retry_after = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(5)
                .max(1);
            return Ok(TokenReply::Limited(Duration::from_secs(retry_after)));
        }
        let status = response.status();
        let kind = response
            .json::<OAuthProblem>()
            .await
            .ok()
            .map(|problem| problem.error);
        match kind.as_deref() {
            Some("authorization_pending") => Ok(TokenReply::Pending),
            Some("slow_down") => Ok(TokenReply::SlowDown),
            Some("access_denied") => Err(unavailable(format!(
                "the device sign-in was denied; {RELOGIN}"
            ))),
            Some("expired_token" | "invalid_grant") if status == StatusCode::BAD_REQUEST => {
                Ok(TokenReply::Dead)
            }
            _ => Err(ClientError::protocol(
                "the instance refused the sign-in request",
            )),
        }
    }

    async fn revoke(&self, refresh: &str) -> bool {
        tokio::time::timeout(
            Duration::from_secs(3),
            self.post("/oauth/revoke", &[("token", refresh)]),
        )
        .await
        .is_ok_and(|reply| reply.is_ok_and(|response| response.status().is_success()))
    }
}

fn valid_user_code(code: &str) -> bool {
    code.len() == 9
        && code.bytes().enumerate().all(|(index, byte)| {
            if index == 4 {
                byte == b'-'
            } else {
                byte.is_ascii_uppercase() || byte.is_ascii_digit()
            }
        })
}

fn open_browser(url: &Url) {
    let opener = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    let _ = Process::new(opener)
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
