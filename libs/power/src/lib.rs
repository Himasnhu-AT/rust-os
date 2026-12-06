//! Power-supply state for the desktop's battery indicator.
//!
//! A [`PowerSupply`] reports whether the machine runs on mains power and, when the hardware has one,
//! the battery. The QEMU `virt` machine this OS targets has no battery and no power-supply device
//! at all (virtio defines none), so its provider [`QemuVirt`] reports exactly that: AC power online,
//! no battery. It never invents a charge level. A real battery driver (ACPI, a fuel gauge, ...)
//! implements the same trait and the desktop shows it without changes; the UI path for a battery is
//! exercised by [`Fake`] in the tests.
#![no_std]
#![forbid(unsafe_code)]

/// Whether mains power is connected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mains {
    Online,
    Offline,
    /// The machine cannot tell (no power-supply device was probed).
    Unknown,
}

/// What a battery is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Charge {
    Charging,
    Discharging,
    Full,
}

/// A battery reading.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Battery {
    percent: u8,
    pub charge: Charge,
    /// Minutes until empty (discharging) or full (charging), when the device reports it.
    pub minutes: Option<u32>,
}

/// A reading that cannot be a battery state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BatteryError {
    /// Charge above 100 percent.
    PercentOutOfRange(u8),
    /// "Full" reported below 100 percent.
    Inconsistent,
}

impl Battery {
    /// A validated reading: the percentage is 0..=100 and `Full` is only reported at 100.
    pub fn new(percent: u8, charge: Charge, minutes: Option<u32>) -> Result<Battery, BatteryError> {
        if percent > 100 {
            return Err(BatteryError::PercentOutOfRange(percent));
        }
        if charge == Charge::Full && percent != 100 {
            return Err(BatteryError::Inconsistent);
        }
        Ok(Battery {
            percent,
            charge,
            minutes,
        })
    }

    pub const fn percent(&self) -> u8 {
        self.percent
    }

    /// Low enough to warn: 15 percent or less and not charging.
    pub const fn is_low(&self) -> bool {
        self.percent <= 15 && !matches!(self.charge, Charge::Charging | Charge::Full)
    }
}

/// Everything the indicator shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status {
    pub mains: Mains,
    pub battery: Option<Battery>,
}

impl Status {
    /// The text of the tray tooltip / quick-settings row.
    pub fn describe(&self, out: &mut impl core::fmt::Write) -> core::fmt::Result {
        match (self.battery, self.mains) {
            (Some(b), _) => {
                write!(out, "Battery {}%", b.percent())?;
                match b.charge {
                    Charge::Charging => write!(out, ", charging")?,
                    Charge::Full => write!(out, ", full")?,
                    Charge::Discharging => write!(out, ", on battery")?,
                }
                if let Some(m) = b.minutes {
                    write!(out, ", {}h {:02}m left", m / 60, m % 60)?;
                }
                Ok(())
            }
            (None, Mains::Online) => write!(out, "AC power (no battery)"),
            (None, Mains::Offline) => write!(out, "No mains power and no battery reported"),
            (None, Mains::Unknown) => write!(out, "Power source unknown"),
        }
    }
}

/// Nothing known about the power source (the state before a provider was probed).
impl Default for Status {
    fn default() -> Self {
        Status {
            mains: Mains::Unknown,
            battery: None,
        }
    }
}

/// A source of power state.
pub trait PowerSupply {
    fn status(&self) -> Status;
}

/// The QEMU `virt` machine: no battery exists, the host supplies the power.
#[derive(Clone, Copy, Default, Debug)]
pub struct QemuVirt;

impl PowerSupply for QemuVirt {
    fn status(&self) -> Status {
        Status {
            mains: Mains::Online,
            battery: None,
        }
    }
}

/// A scripted provider for tests.
#[derive(Clone, Copy, Debug)]
pub struct Fake(pub Status);

impl PowerSupply for Fake {
    fn status(&self) -> Status {
        self.0
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use alloc::string::String;

    fn text(s: Status) -> String {
        let mut o = String::new();
        s.describe(&mut o).unwrap();
        o
    }

    #[test]
    fn qemu_has_ac_and_never_a_battery() {
        let s = QemuVirt.status();
        assert_eq!(s.mains, Mains::Online);
        assert!(s.battery.is_none());
        assert_eq!(text(s), "AC power (no battery)");
    }

    #[test]
    fn battery_validation() {
        assert_eq!(
            Battery::new(101, Charge::Discharging, None),
            Err(BatteryError::PercentOutOfRange(101))
        );
        assert_eq!(
            Battery::new(99, Charge::Full, None),
            Err(BatteryError::Inconsistent)
        );
        assert!(Battery::new(100, Charge::Full, None).is_ok());
        assert!(Battery::new(0, Charge::Discharging, None).is_ok());
    }

    #[test]
    fn low_battery_warns_only_when_not_charging() {
        let d = Battery::new(15, Charge::Discharging, None).unwrap();
        let c = Battery::new(15, Charge::Charging, None).unwrap();
        let ok = Battery::new(16, Charge::Discharging, None).unwrap();
        assert!(d.is_low() && !c.is_low() && !ok.is_low());
    }

    #[test]
    fn fake_provider_describes_each_state() {
        let b = |p, c, m| Status {
            mains: Mains::Offline,
            battery: Some(Battery::new(p, c, m).unwrap()),
        };
        assert_eq!(
            text(Fake(b(42, Charge::Discharging, Some(125))).status()),
            "Battery 42%, on battery, 2h 05m left"
        );
        assert_eq!(
            text(b(80, Charge::Charging, None)),
            "Battery 80%, charging"
        );
        assert_eq!(text(b(100, Charge::Full, None)), "Battery 100%, full");
        let none = |mains| Status {
            mains,
            battery: None,
        };
        assert_eq!(
            text(none(Mains::Offline)),
            "No mains power and no battery reported"
        );
        assert_eq!(text(none(Mains::Unknown)), "Power source unknown");
    }
}
