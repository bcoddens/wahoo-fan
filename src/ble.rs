use anyhow::{Context, Result, anyhow};
use bluer::gatt::remote::Characteristic;
use bluer::{
    Adapter, AdapterEvent, Address, Device, DiscoveryFilter, DiscoveryTransport, Session, Uuid,
};
use futures::StreamExt;
use std::str::FromStr;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::sleep;

/// Example Bluetooth address of the author's Headwind fan
/// (discovered via `hcitool lescan`, name: "HEADWIND 890A"). Kept here for
/// reference only — every fan has its own address, pass yours via `--address`.
/// BLE peripherals commonly use a rotating random address, so yours may differ.
pub const FAN_ADDRESS: &str = "AA:BB:CC:DD:EE:FF";

/// Wahoo proprietary GATT service containing the control/status characteristics.
pub const SERVICE_UUID: &str = "a026ee01-0a7d-4ab3-97fa-f1500f9feb8b";
/// The actual control/status characteristic (service a026ee0c), per
/// github.com/octopusx/bluewind (a prior open-source Headwind reverse-engineering
/// project): read + write-without-response + notify.
pub const CHAR_MAIN: &str = "a026e038-0a7d-4ab3-97fa-f1500f9feb8b";
/// Byte index of the speed value in the notification status payload.
pub const SPEED_BYTE_INDEX: usize = 2;
/// First byte of a status frame (`fd 01 <speed> <mode>`), as opposed to a
/// command ack (`fe <cmd> ..`).
pub const STATUS_FRAME: u8 = 0xfd;

/// Command bytes for CHAR_MAIN, from octopusx/bluewind's headwind/__init__.py.
pub const CMD_ON: [u8; 3] = [0x04, 0x04, 0x02];
pub const CMD_SPEED_MODE: [u8; 2] = [0x04, 0x03];
/// `[0x02, speed]` sets manual speed 0-100; speed=0 doubles as OFF.
pub fn cmd_set_speed(speed: u8) -> [u8; 2] {
    [0x02, speed.min(100)]
}

/// How long to scan for the fan's advertisement before giving up.
const SCAN_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_ATTEMPTS: u32 = 3;

pub struct Fan {
    device: Device,
    characteristic: Characteristic,
    /// Latest status pushed via notification. Kept alive for the whole
    /// connection: this device appears to require an active notification
    /// subscription (CCCD enabled) before it will honor writes at all, and
    /// as a side benefit this gives us a reliably fresh status value instead
    /// of the occasional stale/short echo seen on plain reads.
    latest_status: watch::Receiver<Vec<u8>>,
    notify_task: tokio::task::JoinHandle<()>,
}

impl Fan {
    pub async fn connect(address: &str) -> Result<Self> {
        let session = Session::new().await.context("create bluer session")?;
        let adapter = session
            .default_adapter()
            .await
            .context("get default adapter")?;
        adapter
            .set_powered(true)
            .await
            .context("power on adapter")?;

        let address = Address::from_str(address).context("parse fan address")?;
        let device = adapter.device(address).context("get device handle")?;

        if !device.is_connected().await.unwrap_or(false) {
            // BlueZ may already have the fan cached from a previous scan, in
            // which case a direct connect skips the slow advertisement wait.
            match device.connect().await {
                Ok(()) => {}
                Err(_err) => {
                    // Any transient connect error: BlueZ may not have the fan
                    // cached yet. Scan for it, then retry the connect a few
                    // times before giving up.
                    Self::scan_for(&adapter, address).await?;
                    Self::connect_with_retry(&device).await?;
                }
            }
        }
        // Give GATT service discovery a moment to complete after connecting.
        sleep(Duration::from_millis(500)).await;

        let characteristic = Self::find_characteristic(&device, CHAR_MAIN).await?;

        let initial = characteristic.read().await.context("read initial status")?;
        let (tx, rx) = watch::channel(initial);
        // Subscribe here rather than inside the task so a failure surfaces to
        // the caller: without the subscription the fan ignores writes.
        let stream = characteristic
            .notify()
            .await
            .context("subscribe to status notifications")?;
        let notify_task = tokio::spawn(async move {
            tokio::pin!(stream);
            while let Some(value) = stream.next().await {
                // Command acks (`fe ..`) share this characteristic; only status
                // frames carry the speed byte.
                if value.first() == Some(&STATUS_FRAME) {
                    let _ = tx.send(value);
                }
            }
        });
        // Let the notify subscription (StartNotify/CCCD write) land before any writes.
        sleep(Duration::from_millis(300)).await;

        Ok(Self {
            device,
            characteristic,
            latest_status: rx,
            notify_task,
        })
    }

    /// Runs an LE scan until the fan is seen advertising. BlueZ refuses to
    /// connect to a device it hasn't discovered recently, so without this the
    /// connect fails on a fresh boot even with the fan in range.
    async fn scan_for(adapter: &Adapter, address: Address) -> Result<()> {
        // Best effort: fails harmlessly if another discovery session is active.
        let _ = adapter
            .set_discovery_filter(DiscoveryFilter {
                transport: DiscoveryTransport::Le,
                ..Default::default()
            })
            .await;
        let events = adapter
            .discover_devices_with_changes()
            .await
            .context("start Bluetooth scan")?;
        tokio::pin!(events);

        let found = tokio::time::timeout(SCAN_TIMEOUT, async {
            while let Some(event) = events.next().await {
                let AdapterEvent::DeviceAdded(seen) = event else {
                    continue;
                };
                if seen != address {
                    continue;
                }
                // Already-known devices are replayed at scan start, possibly
                // stale; an RSSI value means it was actually heard just now.
                let device = adapter.device(address)?;
                if device.rssi().await.ok().flatten().is_some() {
                    return Ok::<bool, bluer::Error>(true);
                }
            }
            Ok(false)
        })
        .await;
        // The scan stops when `events` is dropped on return, before connecting.

        match found {
            Ok(Ok(true)) => Ok(()),
            Ok(Err(err)) => Err(err).context("scan for fan"),
            Ok(Ok(false)) | Err(_) => Err(anyhow!(
                "fan {address} not seen within {}s; is it powered on and not connected to another device?",
                SCAN_TIMEOUT.as_secs()
            )),
        }
    }

    /// The first connect right after a scan often fails with a transient
    /// `le-connection-abort-by-local`, so retry a couple of times.
    async fn connect_with_retry(device: &Device) -> Result<()> {
        let mut attempt = 1;
        loop {
            match device.connect().await {
                Ok(()) => return Ok(()),
                Err(_) if attempt < CONNECT_ATTEMPTS => {
                    attempt += 1;
                    sleep(Duration::from_secs(1)).await;
                }
                Err(err) => return Err(err).context("connect to fan"),
            }
        }
    }

    async fn find_characteristic(device: &Device, uuid: &str) -> Result<Characteristic> {
        let target = Uuid::from_str(uuid).context("parse characteristic uuid")?;
        for service in device.services().await.context("list services")? {
            for characteristic in service
                .characteristics()
                .await
                .context("list characteristics")?
            {
                if characteristic
                    .uuid()
                    .await
                    .context("read characteristic uuid")?
                    == target
                {
                    return Ok(characteristic);
                }
            }
        }
        Err(anyhow!("characteristic {uuid} not found"))
    }

    /// Arbitrary characteristic access, for other UUIDs besides CHAR_MAIN.
    pub async fn characteristic(&self, uuid: &str) -> Result<Characteristic> {
        Self::find_characteristic(&self.device, uuid).await
    }

    pub async fn write(&self, uuid: &str, value: &[u8]) -> Result<()> {
        if uuid == CHAR_MAIN {
            return self
                .characteristic
                .write(value)
                .await
                .context("write characteristic");
        }
        self.characteristic(uuid)
            .await?
            .write(value)
            .await
            .context("write characteristic")
    }

    pub async fn read(&self, uuid: &str) -> Result<Vec<u8>> {
        if uuid == CHAR_MAIN {
            return self
                .characteristic
                .read()
                .await
                .context("read characteristic");
        }
        self.characteristic(uuid)
            .await?
            .read()
            .await
            .context("read characteristic")
    }

    /// The latest status pushed via the always-on notification subscription.
    pub fn latest_status(&self) -> Vec<u8> {
        self.latest_status.borrow().clone()
    }

    /// Waits until the latest notified status has speed byte == `target`, or
    /// times out.
    pub async fn wait_for_speed(&mut self, target: u8, timeout: Duration) -> Result<bool> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.latest_status().get(SPEED_BYTE_INDEX) == Some(&target) {
                return Ok(true);
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            tokio::select! {
                changed = self.latest_status.changed() => {
                    if changed.is_err() {
                        return Ok(false);
                    }
                }
                _ = sleep(remaining) => return Ok(false),
            }
        }
    }

    /// Writes a speed command and waits for the notification-confirmed status
    /// to match, retrying a few times since write-without-response gives no
    /// delivery guarantee.
    pub async fn write_speed_verified(&mut self, speed: u8) -> Result<()> {
        let target = speed.min(100);
        for attempt in 0..4 {
            if attempt > 0 {
                sleep(Duration::from_secs(2)).await;
            }
            self.write(CHAR_MAIN, &cmd_set_speed(target)).await?;
            if self.wait_for_speed(target, Duration::from_secs(2)).await? {
                return Ok(());
            }
        }
        Err(anyhow!(
            "speed write not confirmed after retries (wanted {target}, last status {:02x?})",
            self.latest_status()
        ))
    }

    /// Stops the notification subscription and drops the BLE link so the fan
    /// is free for other centrals (it only accepts one connection at a time).
    pub async fn disconnect(self) -> Result<()> {
        // Aborting the task drops the notify stream, which ends the subscription.
        self.notify_task.abort();
        let _ = self.notify_task.await;
        if self.device.is_connected().await.unwrap_or(false) {
            self.device
                .disconnect()
                .await
                .context("disconnect from fan")?;
        }
        Ok(())
    }

    /// Subscribes to notifications and prints each value received for `duration`.
    pub async fn watch_notifications(&self, uuid: &str, duration: Duration) -> Result<()> {
        let characteristic = self.characteristic(uuid).await?;
        let stream = characteristic
            .notify()
            .await
            .context("subscribe to notifications")?;
        tokio::pin!(stream);
        let deadline = tokio::time::Instant::now() + duration;
        loop {
            tokio::select! {
                value = stream.next() => {
                    match value {
                        Some(v) => println!("notify [{uuid}]: {v:02x?}"),
                        None => break,
                    }
                }
                _ = sleep(deadline.saturating_duration_since(tokio::time::Instant::now())) => break,
            }
        }
        Ok(())
    }
}
