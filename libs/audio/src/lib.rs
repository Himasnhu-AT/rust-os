//! The audio-device abstraction behind the desktop's volume control.
//!
//! The QEMU command line this OS is tested with has no sound device, and the kernel has no audio
//! driver yet, so the only provider shipped is [`NoDevice`]: every change request is refused with
//! [`AudioError::NoDevice`] and the UI shows "no audio device" instead of a volume it cannot
//! apply. A driver (virtio-sound later) implements [`AudioDevice`]; [`Fake`] stands in for one in
//! tests. [`Mixer`] holds the user's wish (volume and mute) and only commits it to the device when
//! the device accepts it, so the UI never shows a state the hardware is not in.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

/// Highest volume.
pub const MAX_VOLUME: u8 = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AudioError {
    /// No audio hardware is present.
    NoDevice,
    /// The volume is above [`MAX_VOLUME`].
    OutOfRange(u8),
}

/// A sound output.
pub trait AudioDevice {
    /// Whether a device exists at all.
    fn present(&self) -> bool;
    /// Applies the volume (0..=100) and mute state to the hardware.
    fn apply(&mut self, volume: u8, muted: bool) -> Result<(), AudioError>;
}

impl AudioDevice for alloc::boxed::Box<dyn AudioDevice> {
    fn present(&self) -> bool {
        (**self).present()
    }
    fn apply(&mut self, volume: u8, muted: bool) -> Result<(), AudioError> {
        (**self).apply(volume, muted)
    }
}

/// The honest "nothing there" device.
#[derive(Clone, Copy, Default, Debug)]
pub struct NoDevice;

impl AudioDevice for NoDevice {
    fn present(&self) -> bool {
        false
    }
    fn apply(&mut self, _volume: u8, _muted: bool) -> Result<(), AudioError> {
        Err(AudioError::NoDevice)
    }
}

/// What the volume control shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum View {
    /// No device: the control is disabled.
    #[default]
    Unavailable,
    Muted {
        volume: u8,
    },
    Level {
        volume: u8,
    },
}

/// Volume and mute state in front of a device.
pub struct Mixer<D: AudioDevice> {
    dev: D,
    volume: u8,
    muted: bool,
}

impl<D: AudioDevice> Mixer<D> {
    /// Starts at volume 50, not muted; the state is not pushed to the device until it changes.
    pub fn new(dev: D) -> Self {
        Mixer {
            dev,
            volume: 50,
            muted: false,
        }
    }

    pub fn device(&self) -> &D {
        &self.dev
    }

    pub fn view(&self) -> View {
        if !self.dev.present() {
            View::Unavailable
        } else if self.muted {
            View::Muted {
                volume: self.volume,
            }
        } else {
            View::Level {
                volume: self.volume,
            }
        }
    }

    /// Sets the volume. On error nothing changes.
    pub fn set_volume(&mut self, volume: u8) -> Result<(), AudioError> {
        if volume > MAX_VOLUME {
            return Err(AudioError::OutOfRange(volume));
        }
        self.dev.apply(volume, self.muted)?;
        self.volume = volume;
        Ok(())
    }

    /// Changes the volume by `delta` steps, clamped to 0..=100.
    pub fn adjust(&mut self, delta: i16) -> Result<(), AudioError> {
        let v = (self.volume as i16 + delta).clamp(0, MAX_VOLUME as i16) as u8;
        self.set_volume(v)
    }

    pub fn set_muted(&mut self, muted: bool) -> Result<(), AudioError> {
        self.dev.apply(self.volume, muted)?;
        self.muted = muted;
        Ok(())
    }

    pub fn toggle_mute(&mut self) -> Result<(), AudioError> {
        self.set_muted(!self.muted)
    }
}

/// A device that records what it was asked to do.
#[derive(Clone, Copy, Default, Debug)]
pub struct Fake {
    pub last: Option<(u8, bool)>,
    pub fail: bool,
}

impl AudioDevice for Fake {
    fn present(&self) -> bool {
        true
    }
    fn apply(&mut self, volume: u8, muted: bool) -> Result<(), AudioError> {
        if self.fail {
            return Err(AudioError::NoDevice);
        }
        self.last = Some((volume, muted));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_device_every_change_is_refused_and_the_view_says_so() {
        let mut m = Mixer::new(NoDevice);
        assert_eq!(m.view(), View::Unavailable);
        assert_eq!(m.set_volume(10), Err(AudioError::NoDevice));
        assert_eq!(m.toggle_mute(), Err(AudioError::NoDevice));
        assert_eq!(m.adjust(5), Err(AudioError::NoDevice));
        assert_eq!(m.view(), View::Unavailable);
    }

    #[test]
    fn a_device_receives_volume_and_mute() {
        let mut m = Mixer::new(Fake::default());
        assert_eq!(m.view(), View::Level { volume: 50 });
        m.set_volume(70).unwrap();
        assert_eq!(m.device().last, Some((70, false)));
        m.toggle_mute().unwrap();
        assert_eq!(m.view(), View::Muted { volume: 70 });
        assert_eq!(m.device().last, Some((70, true)));
        m.toggle_mute().unwrap();
        assert_eq!(m.view(), View::Level { volume: 70 });
    }

    #[test]
    fn volume_is_clamped_by_adjust_and_rejected_by_set() {
        let mut m = Mixer::new(Fake::default());
        assert_eq!(m.set_volume(101), Err(AudioError::OutOfRange(101)));
        m.adjust(1000).unwrap();
        assert_eq!(m.view(), View::Level { volume: 100 });
        m.adjust(-1000).unwrap();
        assert_eq!(m.view(), View::Level { volume: 0 });
    }

    #[test]
    fn a_failing_device_leaves_the_state_unchanged() {
        let mut m = Mixer::new(Fake::default());
        m.set_volume(30).unwrap();
        m.device_mut_for_test().fail = true;
        assert_eq!(m.set_volume(60), Err(AudioError::NoDevice));
        assert_eq!(m.set_muted(true), Err(AudioError::NoDevice));
        assert_eq!(m.view(), View::Level { volume: 30 });
    }

    impl Mixer<Fake> {
        fn device_mut_for_test(&mut self) -> &mut Fake {
            &mut self.dev
        }
    }
}
