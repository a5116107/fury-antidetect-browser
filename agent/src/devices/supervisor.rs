// SPDX-License-Identifier: AGPL-3.0-or-later
use super::{
    model::{Action, Device, Launch, Mode, State},
    wire::{self, Message},
};
use crate::store::Store;
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    sync::{mpsc, oneshot, Mutex},
    task::JoinSet,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    ram_mib: u32,
    cores: u8,
    width: u16,
    height: u16,
    density: u16,
    proxy_id: Option<String>,
    pool_id: Option<String>,
    dns_url: String,
    #[serde(default)]
    dns_ca_pem: Option<String>,
}
type Pending = Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;
struct WorkerChannels {
    messages: mpsc::Receiver<Message>,
    pending: Pending,
}
#[derive(Clone)]
struct Runtime {
    generation: String,
    proxy_id: Option<String>,
    lease_id: Option<String>,
    send: mpsc::Sender<Message>,
    pending: Pending,
    sequence: Arc<AtomicU64>,
}
#[derive(Default)]
pub struct Hub {
    gate: Mutex<()>,
    running: Mutex<HashMap<String, Runtime>>,
}

fn worker_command(node: &crate::device_host::Config) -> Result<Command> {
    node.validate()?;
    #[cfg(windows)]
    let mut cmd = {
        let mut cmd = Command::new("wsl.exe");
        cmd.creation_flags(0x08000000);
        cmd.args(["--distribution", &node.distribution, "--exec"]);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new("unshare");
    #[cfg(windows)]
    cmd.arg("unshare");
    cmd.args([
        "--user",
        "--map-root-user",
        "--net",
        "--pid",
        "--mount-proc",
        "--fork",
        "--kill-child=KILL",
        "--",
    ]);
    #[cfg(windows)]
    cmd.arg("/usr/lib/fury/fury-agent");
    #[cfg(not(windows))]
    cmd.arg(std::env::current_exe()?);
    cmd.arg("android-worker")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    Ok(cmd)
}

fn code(error: &anyhow::Error) -> String {
    let value = error.to_string();
    if value.starts_with("device.")
        || value.starts_with("deviceHost.")
        || value.starts_with("fp.follow.")
        || value == "pool.exhausted"
    {
        value
    } else {
        "device.failed".into()
    }
}
pub fn coded(error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<crate::ipc::Coded>().is_some() {
        return error;
    }
    if error.to_string().starts_with("deviceHost.") {
        return crate::device_host::coded(error);
    }
    const KNOWN: &[&str] = &[
        "device.invalid",
        "device.dnsInvalid",
        "device.proxyRequired",
        "device.proxyMissing",
        "device.proxyInvalid",
        "device.nodeRequired",
        "device.resources",
        "device.changed",
        "device.busy",
        "device.missing",
        "device.notRunning",
        "device.confirmRequired",
        "device.recoveryRequired",
        "device.connectionLost",
        "device.commandTimeout",
        "device.commandFailed",
        "device.apkInvalid",
        "device.apkIntegrity",
        "device.apkInstallFailed",
        "device.apkBusy",
        "device.inputInvalid",
        "device.inputUnavailable",
        "device.inputPackageFailed",
        "device.inputInstallFailed",
        "device.inputEnableFailed",
        "device.inputForwardFailed",
        "device.inputUnconfirmed",
        "device.inputRejected",
        "device.noEditor",
        "device.leaseBusy",
        "device.processExited",
        "device.bootTimeout",
        "device.workerExited",
        "device.exitUnconfirmed",
        "device.closeFirst",
        "device.failed",
        "pool.exhausted",
    ];
    let value = code(&error);
    let key = KNOWN
        .iter()
        .copied()
        .find(|key| *key == value)
        .unwrap_or("device.failed");
    crate::ipc::Coded {
        code: key,
        message: key.into(),
    }
    .into()
}

impl Hub {
    pub async fn initialize(&self, store: &Store) -> Result<()> {
        for mut device in store.devices().await? {
            if device.state.active() && !self.running.lock().await.contains_key(&device.id) {
                let revision = device.revision.clone();
                device.recover_after_restart();
                store.save_device(&device, Some(&revision)).await?;
            }
        }
        Ok(())
    }
    pub async fn active(&self) -> bool {
        !self.running.lock().await.is_empty()
    }
    pub async fn uses_proxy(&self, id: &str) -> bool {
        self.running
            .lock()
            .await
            .values()
            .any(|run| run.proxy_id.as_deref() == Some(id))
    }
    pub async fn dispatch(
        self: &Arc<Self>,
        store: &Store,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        if method == "list" {
            let _gate = self.gate.lock().await;
            self.initialize(store).await?;
            return Ok(json!({"items":store.devices().await?}));
        }
        if method == "call" {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("device.invalid"))?;
            let generation = params
                .get("generation")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("device.invalid"))?;
            let action: Action =
                serde_json::from_value(params.get("command").cloned().unwrap_or(Value::Null))
                    .map_err(|_| anyhow::anyhow!("device.invalid"))?;
            ensure!(!matches!(action, Action::Stop), "device.confirmRequired");
            let run = self
                .running
                .lock()
                .await
                .get(id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("device.notRunning"))?;
            ensure!(run.generation == generation, "device.changed");
            let record = store
                .device(id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("device.missing"))?;
            ensure!(record.state == State::Running, "device.notRunning");
            return Self::call(&run, action).await;
        }
        let _gate = self.gate.lock().await;
        if method == "create" {
            let value: Create =
                serde_json::from_value(params).map_err(|_| anyhow::anyhow!("device.invalid"))?;
            let node = serde_json::from_value(
                store
                    .local_value("device_host")
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("device.nodeRequired"))?,
            )?;
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            let mut device = Device {
                id: uuid::Uuid::now_v7().to_string(),
                name: value.name.trim().to_owned(),
                node,
                ram_mib: value.ram_mib,
                cores: value.cores,
                width: value.width,
                height: value.height,
                density: value.density,
                proxy_id: value.proxy_id,
                pool_id: value.pool_id,
                dns_url: value.dns_url.trim().to_owned(),
                dns_ca_pem: value.dns_ca_pem,
                state: State::Creating,
                generation: uuid::Uuid::now_v7().to_string(),
                revision: uuid::Uuid::now_v7().to_string(),
                created_at: now,
                updated_at: now,
                last_error: None,
            };
            device.validate()?;
            // Probe before persisting. Invalid/offline nodes don't create ghost rows.
            let launch = Self::launch(&device, Mode::Prepare).await?;
            device.generation = launch.generation.clone();
            device.changed();
            store.save_device(&device, None).await?;
            self.spawn(store, device.clone(), launch, None, None, None)
                .await;
            return Ok(json!(device));
        }
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("device.invalid"))?;
        let mut device = store
            .device(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("device.missing"))?;
        ensure!(
            params.get("revision").and_then(Value::as_str) == Some(&device.revision),
            "device.changed"
        );
        let revision = device.revision.clone();
        match method {
            "start" => {
                ensure!(!self.running.lock().await.contains_key(id), "device.busy");
                let launch = Self::launch(&device, Mode::Run).await?;
                device.begin(launch.generation.clone())?;
                let pool = match device.pool_id.as_deref() {
                    Some(pool) => Some(
                        store
                            .lease_proxy_for_device(pool, id)
                            .await?
                            .ok_or_else(|| anyhow::anyhow!("pool.exhausted"))?,
                    ),
                    None => None,
                };
                let mut lease = pool
                    .as_ref()
                    .map(|l| crate::ipc::PendingProxyLease::new(store, l.id.clone()));
                let proxy_id = pool
                    .as_ref()
                    .map(|l| l.proxy_id.clone())
                    .or_else(|| device.proxy_id.clone())
                    .ok_or_else(|| anyhow::anyhow!("device.proxyRequired"))?;
                // No worker exists before every fallible routing operation succeeds.
                let route = async {
                    let proxy = store
                        .proxy(&proxy_id)
                        .await?
                        .ok_or_else(|| anyhow::anyhow!("device.proxyMissing"))?;
                    let exit = crate::parse_upstream(&proxy.url())
                        .map_err(|_| anyhow::anyhow!("device.proxyInvalid"))?;
                    ensure!(
                        matches!(
                            exit,
                            crate::relay::Upstream::Http { .. }
                                | crate::relay::Upstream::Socks5 { .. }
                        ),
                        "device.proxyInvalid"
                    );
                    store.front_proxy().await?.route(exit)
                }
                .await;
                let route = match route {
                    Ok(route) => route,
                    Err(error) => {
                        if let Some(lease) = lease.as_mut() {
                            lease.release_now().await?;
                        }
                        return Err(error);
                    }
                };
                if let Err(error) = store.save_device(&device, Some(&revision)).await {
                    if let Some(lease) = lease.as_mut() {
                        lease.release_now().await?;
                    }
                    return Err(error);
                }
                self.spawn(
                    store,
                    device.clone(),
                    launch,
                    Some(route),
                    lease,
                    Some(proxy_id),
                )
                .await;
                Ok(json!(device))
            }
            "stop" => {
                ensure!(
                    params.get("confirmed").and_then(Value::as_bool) == Some(true),
                    "device.confirmRequired"
                );
                let run = self
                    .running
                    .lock()
                    .await
                    .get(id)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("device.notRunning"))?;
                ensure!(
                    matches!(device.state, State::Starting | State::Running),
                    "device.busy"
                );
                device.mark(&run.generation, State::Stopping, None);
                store.save_device(&device, Some(&revision)).await?;
                run.send
                    .send(Message::Call {
                        id: 0,
                        action: Action::Stop,
                    })
                    .await
                    .map_err(|_| anyhow::anyhow!("device.connectionLost"))?;
                Ok(json!(device))
            }
            "recover" | "delete" => {
                ensure!(
                    params.get("confirmed").and_then(Value::as_bool) == Some(true),
                    "device.confirmRequired"
                );
                ensure!(
                    !self.running.lock().await.contains_key(id) && !device.state.active(),
                    "device.busy"
                );
                let launch = Self::launch(
                    &device,
                    if method == "delete" {
                        Mode::Delete
                    } else {
                        Mode::Recover
                    },
                )
                .await?;
                device.generation = launch.generation.clone();
                device.state = State::Stopping;
                device.last_error = None;
                device.changed();
                store.save_device(&device, Some(&revision)).await?;
                self.spawn(store, device.clone(), launch, None, None, None)
                    .await;
                Ok(json!(device))
            }
            _ => anyhow::bail!("device.invalid"),
        }
    }
    async fn launch(device: &Device, mode: Mode) -> Result<Launch> {
        let report = crate::device_host::probe(&device.node).await?;
        ensure!(!report.data_root.is_empty(), "device.nodeRequired");
        if matches!(mode, Mode::Prepare | Mode::Run) {
            ensure!(report.verified, "device.nodeRequired");
            ensure!(
                report.memory_available
                    >= u64::from(device.ram_mib) * 1024 * 1024 + 512 * 1024 * 1024,
                "device.resources"
            );
        }
        let launch = Launch {
            id: device.id.clone(),
            generation: uuid::Uuid::now_v7().to_string(),
            sdk_root: report.sdk_root,
            data_root: report.data_root,
            ram_mib: device.ram_mib,
            cores: device.cores,
            width: device.width,
            height: device.height,
            density: device.density,
            mode,
        };
        launch.validate()?;
        Ok(launch)
    }
    async fn spawn(
        self: &Arc<Self>,
        store: &Store,
        device: Device,
        launch: Launch,
        route: Option<crate::relay::Upstream>,
        mut lease: Option<crate::ipc::PendingProxyLease>,
        proxy_id: Option<String>,
    ) {
        let (send, receive) = mpsc::channel(64);
        let pending = Pending::default();
        let run = Runtime {
            generation: device.generation.clone(),
            proxy_id,
            lease_id: lease.as_ref().map(|l| l.id.clone()),
            send,
            pending,
            sequence: Arc::new(AtomicU64::new(1)),
        };
        self.running
            .lock()
            .await
            .insert(device.id.clone(), run.clone());
        if let Some(lease) = lease.as_mut() {
            lease.transfer_to_running();
        }
        let lease = lease.map(|l| l.id.clone());
        let hub = Arc::clone(self);
        let store = store.clone();
        tokio::spawn(async move {
            let result = hub
                .supervise(
                    &store,
                    &device,
                    &launch,
                    route,
                    WorkerChannels { messages: receive, pending: run.pending.clone() },
                )
                .await;
            let _gate = hub.gate.lock().await;
            let mut handles = hub.running.lock().await;
            if handles
                .get(&device.id)
                .is_some_and(|r| r.generation == device.generation)
            {
                handles.remove(&device.id);
            }
            drop(handles);
            for (_, reply) in run
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .drain()
            {
                let _ = reply.send(Err(anyhow::anyhow!("device.connectionLost")));
            }
            let mut current = match store.device(&device.id).await {
                Ok(Some(record)) if record.generation == device.generation => record,
                _ => return,
            };
            let revision = current.revision.clone();
            match result {
                Ok(()) => {
                    if let Some(lease) = lease {
                        if let Err(error) = store.release_proxy_lease(&lease).await {
                            tracing::error!(error=%error,"device lease release failed");
                            return;
                        }
                    }
                    if matches!(launch.mode, Mode::Recover | Mode::Delete) {
                        if let Err(error) = store.recover_device_leases(&device.id).await {
                            tracing::error!(error=%error,"device recovery lease release failed");
                            return;
                        }
                    }
                    if matches!(launch.mode, Mode::Delete) {
                        if let Err(error) = store.delete_device(&device.id, &revision).await {
                            tracing::error!(error=%error,"device record delete failed");
                        }
                        return;
                    }
                    current.mark(&device.generation, State::Stopped, None);
                }
                Err(error) => {
                    if let Some(lease) = lease {
                        let _ = store.mark_proxy_lease_for_recovery(&lease, None).await;
                    }
                    current.mark(&device.generation, State::NeedsRecovery, Some(code(&error)));
                }
            }
            if let Err(error) = store.save_device(&current, Some(&revision)).await {
                tracing::error!(error=%error,"device final state write failed");
            }
        });
    }
    async fn call(run: &Runtime, action: Action) -> Result<Value> {
        let id = run.sequence.fetch_add(1, Ordering::Relaxed);
        let (send, receive) = oneshot::channel();
        {
            let mut pending = run.pending.lock().unwrap_or_else(|e| e.into_inner());
            ensure!(pending.len() < 8, "device.busy");
            pending.insert(id, send);
        }
        let result = tokio::time::timeout(Duration::from_secs(100), async {
            run.send
                .send(Message::Call { id, action })
                .await
                .map_err(|_| anyhow::anyhow!("device.connectionLost"))?;
            receive
                .await
                .map_err(|_| anyhow::anyhow!("device.connectionLost"))?
        })
        .await;
        run.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        result.map_err(|_| anyhow::anyhow!("device.commandTimeout"))?
    }
    async fn supervise(
        &self,
        store: &Store,
        device: &Device,
        launch: &Launch,
        route: Option<crate::relay::Upstream>,
        mut channels: WorkerChannels,
    ) -> Result<()> {
        // Windows resolves/dials the front here. Neither credentials nor an
        // accidental Windows loopback interpretation reaches the Linux worker.
        let network = if let Some(route) = route {
            let resolver = Arc::new(
                crate::device_network::dns::Resolver::new(
                    route.clone(),
                    &device.dns_url,
                    device.dns_ca_pem.as_deref(),
                )
                .await?,
            );
            Some((route, resolver))
        } else {
            None
        };
        #[cfg(windows)]
        ensure!(
            crate::device_host::nodes()
                .await?
                .contains(&device.node.distribution),
            "deviceHost.nodeUnavailable"
        );
        let mut child = worker_command(&device.node)?.spawn()?;
        let result = self
            .pump(
                store,
                device,
                launch,
                network,
                &mut child,
                &mut channels,
            )
            .await;
        if result.is_err() {
            let _ = child.start_kill();
        }
        let status = tokio::time::timeout(Duration::from_secs(25), child.wait()).await;
        match status {
            Ok(Ok(status)) => {
                result?;
                ensure!(status.success(), "device.workerExited");
                Ok(())
            }
            _ => {
                let _ = child.kill().await;
                anyhow::bail!("device.exitUnconfirmed")
            }
        }
    }
    async fn pump(
        &self,
        store: &Store,
        device: &Device,
        launch: &Launch,
        network: Option<(
            crate::relay::Upstream,
            Arc<crate::device_network::dns::Resolver>,
        )>,
        child: &mut Child,
        channels: &mut WorkerChannels,
    ) -> Result<()> {
        let WorkerChannels { messages, pending } = channels;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("device.protocol"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("device.protocol"))?;
        wire::write(
            &mut input,
            &Message::Hello {
                launch: launch.clone(),
            },
        )
        .await?;
        let (out, mut outgoing) = mpsc::channel(64);
        let (wire_host, wire_network) = tokio::io::duplex(256 * 1024);
        let (mut frame_reader, mut frame_writer) = tokio::io::split(wire_host);
        let mut jobs = JoinSet::<Result<()>>::new();
        let (received, mut incoming) = mpsc::channel(64);
        jobs.spawn(async move {
            wire::receive(output, received).await;
            std::future::pending::<Result<()>>().await
        });
        if let Some((route, resolver)) = network {
            jobs.spawn(async move {
                crate::device_network::serve(wire_network, route, Some(resolver)).await?;
                anyhow::bail!("device.networkFailed")
            });
            let out = out.clone();
            jobs.spawn(async move {
                loop {
                    let length = frame_reader.read_u32().await? as usize;
                    ensure!((14..=1514).contains(&length), "device.protocol");
                    let mut frame = vec![0; length];
                    frame_reader.read_exact(&mut frame).await?;
                    out.send(Message::Frame {
                        data: STANDARD.encode(frame),
                    })
                    .await?;
                }
            });
        }
        let mut stop_requested = false;
        let mut stopping_since = None;
        let mut monitor = tokio::time::interval(Duration::from_secs(1));
        let mut terminal = None;
        let deadline = tokio::time::sleep(Duration::from_secs(210));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                message=incoming.recv()=>match message.ok_or_else(||anyhow::anyhow!("device.connectionLost"))??{
                    None=>break,
                    Some(Message::Failed{code})=>return Err(coded(anyhow::anyhow!(code))),
                    Some(Message::Frame{data})=>{ensure!(matches!(launch.mode,Mode::Run) && data.len()<=2020,"device.protocol");
                        let frame=STANDARD.decode(data)?;ensure!((14..=1514).contains(&frame.len()),"device.protocol");
                        frame_writer.write_u32(frame.len() as u32).await?;frame_writer.write_all(&frame).await?;},
                    Some(Message::Reply{id,result,error})=>{if let Some(reply)=pending.lock().unwrap_or_else(|e|e.into_inner()).remove(&id){
                        let _=reply.send(match (result,error){(Some(value),None)=>Ok(value),(_,Some(error)) if error.starts_with("device.")=>Err(anyhow::anyhow!(error)),_=>Err(anyhow::anyhow!("device.protocol"))});}},
                    Some(Message::Event{state})=>{terminal=Some(state.clone());if state=="running"{
                        let lease=self.running.lock().await.get(&device.id).and_then(|run|run.lease_id.clone());
                        if let Some(lease)=lease{ensure!(store.activate_proxy_lease(&lease,child.id().ok_or_else(||anyhow::anyhow!("device.workerExited"))?).await?,"device.leaseBusy");}
                        let mut current=store.device(&device.id).await?.ok_or_else(||anyhow::anyhow!("device.missing"))?;let revision=current.revision.clone();
                        ensure!(current.generation==device.generation,"device.changed");if current.state!=State::Stopping{current.mark(&device.generation,State::Running,None);store.save_device(&current,Some(&revision)).await?;}
                    }},
                    _=>anyhow::bail!("device.protocol"),
                },
                Some(message)=messages.recv()=>{if matches!(message,Message::Call{action:Action::Stop,..}){stop_requested=true;stopping_since=Some(tokio::time::Instant::now());}
                    wire::write(&mut input,&message).await?;},
                Some(message)=outgoing.recv()=>wire::write(&mut input,&message).await?,
                Some(result)=jobs.join_next()=>{result??;anyhow::bail!("device.networkFailed");},
                _=&mut deadline,if terminal.as_deref()!=Some("running")=>anyhow::bail!("device.bootTimeout"),
                _=monitor.tick()=>{ensure!(!stopping_since.is_some_and(|since|since.elapsed()>Duration::from_secs(40)),"device.exitUnconfirmed");},
            }
        }
        ensure!(
            match launch.mode {
                Mode::Run => stop_requested,
                Mode::Delete => terminal.as_deref() == Some("deleted"),
                _ => terminal.as_deref() == Some("stopped"),
            },
            "device.connectionLost"
        );
        Ok(())
    }
}
