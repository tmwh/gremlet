//! The command line every spike binary shares. `spike-<harness> <command>`.

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::layout::Spike;
use crate::profile::SpikeAdapter;
use crate::tests::{Runner, MAIN};

#[derive(Parser)]
#[command(about = "Gremlet M0 harness spike (docs/architecture.md section 17.1)")]
struct Cli {
    /// Account label instead of the adapter's first account (see `accounts`).
    #[arg(long, global = true)]
    account: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Binary, version, and declared capabilities.
    Probe,
    /// The accounts this adapter knows and where their homes are.
    Accounts,
    /// The sign-in command for an account home, to be run by the member.
    LoginCommand,
    /// Signed-in identity and limit state, without a model turn.
    Status,
    /// Run tests: s1 s2 s3 s4 s5 s7 s8, or `all` for those in order. Section 20: s10 (= s10-native
    /// s10-steer, each optionally :<cases> such as s10-native:2,3) and s11 (= s11-main s11-sub
    /// s11-home; also s11-subnoclaude). s12 covers S12 and S13 (see `confine.rs`).
    Test { tests: Vec<String> },
    /// The files that make up an issue's session.
    Layout {
        #[arg(long, default_value = MAIN)]
        issue: String,
    },
    /// S6, source side: export the session bundle and a workspace checkpoint.
    Export {
        #[arg(long, default_value = MAIN)]
        issue: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// S6, target side: import a bundle and checkpoint.
    Import {
        #[arg(long, default_value = MAIN)]
        issue: String,
        #[arg(long)]
        bundle: PathBuf,
    },
    /// S6, target side: resume the imported session and check it (direction: ab or ba).
    S6Resume {
        #[arg(long, default_value = MAIN)]
        issue: String,
        #[arg(long)]
        direction: String,
    },
}

pub fn main(adapter: Box<dyn SpikeAdapter>) -> ! {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let code = match rt.block_on(run(adapter.as_ref())) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            2
        }
    };
    std::process::exit(code)
}

async fn run(adapter: &dyn SpikeAdapter) -> Result<i32> {
    let cli = Cli::parse();
    let mut spike = Spike::from_env()?;
    let desc = adapter.descriptor();
    match cli.command {
        Command::Probe => {
            let inst = adapter.probe(&spike.host).await?;
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({"descriptor": desc, "installation": inst}))?);
            Ok(if inst.version == desc.tested_version { 0 } else { 1 })
        }
        Command::Accounts => {
            for a in adapter.accounts() {
                let home = spike.root.join("accounts").join(format!("{}-{}", desc.name, a.label));
                println!("{}\tprovider={}\t{}\t{}", a.label, a.provider, a.key_env.map(|k| format!("api key from {k}")).unwrap_or_else(|| "subscription".into()), home.display());
            }
            Ok(0)
        }
        Command::LoginCommand => {
            let account = spike.account(adapter, cli.account.as_deref())?;
            let spec = adapter.login_command(&spike.host, &account)?;
            println!("{}", spec.shell_line());
            Ok(0)
        }
        Command::Status => {
            let account = spike.account(adapter, cli.account.as_deref())?;
            let mut s = adapter.account_status(&spike.host, &account).await?;
            s.identity_hint = s.identity_hint.map(|i| crate::tests::redact_identity(&i));
            println!("{}", serde_json::to_string_pretty(&s)?);
            Ok(if s.signed_in { 0 } else { 1 })
        }
        Command::Layout { issue } => {
            let account = spike.account(adapter, cli.account.as_deref())?;
            let state = spike.load_state(&desc.name, &issue)?;
            let sc = spike.session_cx(&desc.name, &issue, account, &state)?;
            println!("{}", serde_json::to_string_pretty(&adapter.session_layout(&sc)?)?);
            Ok(0)
        }
        Command::Test { tests } => {
            let inst = adapter.probe(&spike.host).await?;
            let mut runner = Runner::new(spike, adapter, inst, cli.account);
            let names: Vec<String> = if tests.iter().any(|t| t == "all") {
                ["s1", "s2", "s3", "s4", "s5", "s7", "s8"].iter().map(|s| s.to_string()).collect()
            } else {
                tests
                    .into_iter()
                    .flat_map(|t| match t.to_lowercase().as_str() {
                        "s10" => vec!["s10-native".to_string(), "s10-steer".to_string()],
                        "s11" => vec!["s11-main".to_string(), "s11-sub".to_string(), "s11-home".to_string()],
                        _ => vec![t],
                    })
                    .collect()
            };
            let mut failed = 0;
            for t in names {
                let rep = match t.to_lowercase().as_str() {
                    "s1" => runner.s1().await,
                    "s2" => runner.s2().await,
                    "s3" => runner.s3().await,
                    "s4" => runner.s4().await,
                    "s5" => runner.s5().await,
                    "s7" => runner.s7().await,
                    "s8" => runner.s8().await,
                    "s12" => runner.s12().await,
                    other if other.starts_with("s10-native") || other.starts_with("s10-steer") => {
                        let (name, only) = match other.split_once(':') {
                            Some((n, o)) => (n, Some(o)),
                            None => (other, None),
                        };
                        let mech = if name == "s10-native" { crate::context::Mech::Native } else { crate::context::Mech::Steer };
                        runner.s10(mech, only).await
                    }
                    other if other.starts_with("s11-") => runner.s11(&other["s11-".len()..]).await,
                    other => anyhow::bail!("unknown test {other}"),
                };
                match rep {
                    Ok(r) if matches!(r.verdict, crate::report::Verdict::Pass | crate::report::Verdict::PassWithWorkaround) => {}
                    Ok(_) => failed += 1,
                    Err(e) => {
                        eprintln!("{t}: error: {e:#}");
                        failed += 1;
                    }
                }
            }
            Ok(if failed == 0 { 0 } else { 1 })
        }
        Command::Export { issue, out } => {
            let inst = adapter.probe(&spike.host).await?;
            let mut runner = Runner::new(spike, adapter, inst, cli.account);
            let m = runner.export(&issue, &out).await?;
            println!("exported {} files of session {} to {}", m.files.len(), m.origin.harness_session_id, out.display());
            for f in &m.files {
                println!("  {:?} {} {} bytes", f.file.root, f.file.rel.display(), f.size);
            }
            Ok(0)
        }
        Command::Import { issue, bundle } => {
            let inst = adapter.probe(&spike.host).await?;
            let mut runner = Runner::new(spike, adapter, inst, cli.account);
            let r = runner.import(&issue, &bundle).await?;
            println!("{}", serde_json::to_string_pretty(&r)?);
            Ok(0)
        }
        Command::S6Resume { issue, direction } => {
            let inst = adapter.probe(&spike.host).await?;
            let mut runner = Runner::new(spike, adapter, inst, cli.account);
            let r = runner.s6_resume(&issue, &direction).await?;
            Ok(if matches!(r.verdict, crate::report::Verdict::Pass | crate::report::Verdict::PassWithWorkaround) { 0 } else { 1 })
        }
    }
}
