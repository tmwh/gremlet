//! The orchestrator role (architecture section 5, ADR-0013): reconcilers over Postgres. Each
//! pass claims the organizations whose orchestration is due, resolves their due waits,
//! dispatches every team with work, places queued runs, and sends cancels. A pass runs when a
//! transaction on any replica signals new work, and every second regardless, so the timer sweep
//! never waits longer than that. Any number of replicas can run it: the database decides which
//! one works on an organization, and the locks of section 5.3 hold whatever they do.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use gremlet_ops::{ChannelError, Platform, RunAssignment, RunCancel, RunChannel, WorkerChooser};

/// The timer sweep's period (section 5.8).
const TICK: Duration = Duration::from_secs(1);

pub struct Orchestrator {
    platform: Arc<Platform>,
    chooser: Arc<dyn WorkerChooser>,
    channel: Arc<dyn RunChannel>,
}

impl Orchestrator {
    pub fn new(
        platform: Arc<Platform>,
        chooser: Arc<dyn WorkerChooser>,
        channel: Arc<dyn RunChannel>,
    ) -> Self {
        Self {
            platform,
            chooser,
            channel,
        }
    }

    /// One pass. Returns how many organizations it worked on.
    pub async fn pass(&self) -> gremlet_ops::Result<usize> {
        self.platform
            .orchestrate_due(self.chooser.as_ref(), self.channel.as_ref())
            .await
    }

    /// Runs passes until `shutdown` completes.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        tokio::pin!(shutdown);
        let mut signals = None;
        loop {
            if let Err(error) = self.pass().await {
                tracing::warn!(%error, "an orchestration pass failed");
            }
            if signals.is_none() {
                signals = match self.platform.orchestration_signals().await {
                    Ok(signals) => Some(signals),
                    Err(error) => {
                        tracing::warn!(%error, "cannot listen for orchestration signals; polling");
                        None
                    }
                };
            }
            let signal = async {
                match signals.as_mut() {
                    Some(listener) => {
                        if listener.next().await.is_err() {
                            signals = None;
                        }
                    }
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = &mut shutdown => return,
                () = signal => {}
                () = tokio::time::sleep(TICK) => {}
            }
        }
    }
}

/// The run channel until the gateway's run frames exist: no worker is ever connected, so runs
/// wait in the queue as `worker_offline`.
pub struct NoWorkerConnection;

#[async_trait]
impl RunChannel for NoWorkerConnection {
    async fn assign(&self, _: RunAssignment) -> Result<(), ChannelError> {
        Err(ChannelError::NotConnected)
    }

    async fn cancel(&self, _: RunCancel) -> Result<(), ChannelError> {
        Err(ChannelError::NotConnected)
    }
}
