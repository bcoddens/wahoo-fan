use crate::ble::{self, Fan as BleFan};
use anyhow::{Result, anyhow};
use std::time::Duration;
use tokio::time::sleep;

const SPEED_STEP: u8 = 25;

/// Rounds a raw speed (0-100) to the nearest 25% step the app itself uses.
fn snap_speed(raw: u8) -> u8 {
    let step = u16::from(SPEED_STEP);
    let snapped = ((u16::from(raw) + step / 2) / step * step).min(100);
    u8::try_from(snapped).unwrap_or(100)
}

/// Snapped speed from a status payload, or `None` if the payload is too short.
fn speed_from_status(status: &[u8]) -> Option<u8> {
    status.get(ble::SPEED_BYTE_INDEX).copied().map(snap_speed)
}

fn next_speed_up(current: u8) -> u8 {
    current.saturating_add(SPEED_STEP).min(100)
}

fn next_speed_down(current: u8) -> u8 {
    current.saturating_sub(SPEED_STEP)
}

pub struct Fan {
    inner: BleFan,
}

impl Fan {
    pub async fn connect(address: &str) -> Result<Self> {
        Ok(Self {
            inner: BleFan::connect(address).await?,
        })
    }

    /// Releases the BLE connection so other devices can connect to the fan.
    pub async fn disconnect(self) -> Result<()> {
        self.inner.disconnect().await
    }

    /// Best-known current speed, snapped to a 25% step. Prefers the
    /// notification-fed status and falls back to a direct characteristic read.
    /// Errors if neither payload contains a speed byte.
    async fn resolved_speed(&mut self) -> Result<u8> {
        if let Some(speed) = speed_from_status(&self.inner.latest_status()) {
            return Ok(speed);
        }
        let status = self.inner.read(ble::CHAR_MAIN).await?;
        speed_from_status(&status)
            .ok_or_else(|| anyhow!("current speed unknown (status {status:02x?})"))
    }

    pub async fn power_on(&mut self) -> Result<()> {
        // CMD_ON only selects manual mode; the fan stays still at speed 0
        // (status `fd 01 00 04`), so also start it at the lowest step.
        self.inner.write(ble::CHAR_MAIN, &ble::CMD_ON).await?;
        sleep(Duration::from_millis(500)).await;
        if self.resolved_speed().await? > 0 {
            return Ok(());
        }
        self.inner.write_speed_verified(SPEED_STEP).await
    }

    pub async fn power_off(&mut self) -> Result<()> {
        self.inner.write_speed_verified(0).await
    }

    pub async fn speed_up(&mut self) -> Result<()> {
        let next = next_speed_up(self.resolved_speed().await?);
        self.inner.write_speed_verified(next).await
    }

    pub async fn speed_down(&mut self) -> Result<()> {
        let next = next_speed_down(self.resolved_speed().await?);
        self.inner.write_speed_verified(next).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_rounds_to_nearest_step() {
        assert_eq!(snap_speed(0), 0);
        assert_eq!(snap_speed(12), 0);
        assert_eq!(snap_speed(13), 25);
        assert_eq!(snap_speed(37), 25);
        assert_eq!(snap_speed(38), 50);
        assert_eq!(snap_speed(100), 100);
    }

    #[test]
    fn snap_clamps_out_of_range_values() {
        assert_eq!(snap_speed(101), 100);
        assert_eq!(snap_speed(255), 100);
    }

    #[test]
    fn speed_from_status_requires_speed_byte() {
        assert_eq!(speed_from_status(&[]), None);
        assert_eq!(speed_from_status(&[0x01, 0x02]), None);
        assert_eq!(speed_from_status(&[0x01, 0x02, 48]), Some(50));
    }

    #[test]
    fn step_up_and_down_stay_in_range() {
        assert_eq!(next_speed_up(0), 25);
        assert_eq!(next_speed_up(75), 100);
        assert_eq!(next_speed_up(100), 100);
        assert_eq!(next_speed_down(100), 75);
        assert_eq!(next_speed_down(25), 0);
        assert_eq!(next_speed_down(0), 0);
    }
}
