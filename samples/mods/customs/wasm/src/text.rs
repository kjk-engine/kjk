//! The facts of an event, as the engine writes its own: a line `name=value` for each.

/// Room for three facts with short names.
const MOST_BYTES: usize = 64;

pub struct Facts {
    bytes: [u8; MOST_BYTES],
    len: usize,
}

impl Facts {
    pub fn new() -> Self {
        Self {
            bytes: [0; MOST_BYTES],
            len: 0,
        }
    }

    /// Adds a fact. A character that has no room is left out.
    pub fn with(mut self, name: &str, value: u32) -> Self {
        if self.len > 0 {
            self.put(b'\n');
        }
        name.bytes().for_each(|byte| self.put(byte));
        self.put(b'=');
        let mut unit = 1;
        while value / unit >= 10 {
            unit *= 10;
        }
        while unit > 0 {
            self.put(b'0' + (value / unit % 10) as u8);
            unit /= 10;
        }
        self
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    fn put(&mut self, byte: u8) {
        if let Some(place) = self.bytes.get_mut(self.len) {
            *place = byte;
            self.len += 1;
        }
    }
}
