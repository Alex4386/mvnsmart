//! NMEA replay for --gps-nmea: the file is split into one-second epochs, each starting at a sentence of the same
//! type ("GPRMC", "GPGGA", ...) as the file's first sentence, and epoch k is fed k seconds after start.

use crate::constants::NMEA_PERIOD_MS;

pub struct NmeaFeed {
    epochs: Vec<Vec<u8>>,
    next: usize,
}

fn sentence_type(line: &str) -> &str {
    line.get(1..).and_then(|s| s.split(',').next()).unwrap_or("")
}

impl NmeaFeed {
    pub fn parse(text: &str) -> NmeaFeed {
        let mut epochs: Vec<Vec<u8>> = Vec::new();
        let mut first: Option<String> = None;
        for line in text.lines().map(str::trim).filter(|l| l.starts_with('$') || l.starts_with('!')) {
            let ty = sentence_type(line);
            match &first {
                None => {
                    first = Some(ty.to_string());
                    epochs.push(Vec::new());
                }
                Some(f) if f == ty => epochs.push(Vec::new()),
                _ => {}
            }
            if let Some(e) = epochs.last_mut() {
                e.extend_from_slice(line.as_bytes());
                e.extend_from_slice(b"\r\n");
            }
        }
        NmeaFeed { epochs, next: 0 }
    }

    pub fn load(path: &std::path::Path) -> Result<NmeaFeed, String> {
        let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(NmeaFeed::parse(&String::from_utf8_lossy(&b)))
    }

    pub fn len(&self) -> usize {
        self.epochs.len()
    }

    /// Epochs due at `elapsed_ms` that were not fed yet.
    pub fn due(&mut self, elapsed_ms: f64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while self.next < self.epochs.len() && self.next as f64 * NMEA_PERIOD_MS <= elapsed_ms {
            out.push(self.epochs[self.next].clone());
            self.next += 1;
        }
        out
    }

    /// ms (since start) of the next epoch, if any.
    pub fn next_due_ms(&self) -> Option<f64> {
        (self.next < self.epochs.len()).then_some(self.next as f64 * NMEA_PERIOD_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epochs() {
        let t = "junk\n$GPRMC,1*00\n$GPGGA,1*00\r\n$GPGSV,1*00\n$GPRMC,2*00\n$GPGGA,2*00\n";
        let mut f = NmeaFeed::parse(t);
        assert_eq!(f.len(), 2);
        let d = f.due(0.0);
        assert_eq!(d, vec![b"$GPRMC,1*00\r\n$GPGGA,1*00\r\n$GPGSV,1*00\r\n".to_vec()]);
        assert_eq!(f.next_due_ms(), Some(1000.0));
        assert!(f.due(999.0).is_empty());
        assert_eq!(f.due(5000.0).len(), 1);
        assert_eq!(f.next_due_ms(), None);
    }
}
