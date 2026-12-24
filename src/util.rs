use std::time::Duration;

use rand::RngExt;

/// Delays that double with every step, with a bit of randomness.
#[derive(Debug, Clone)]
pub struct Backoff {
    steps: u32,
    maximum: Duration,
}

impl Backoff {
    pub fn new(maximum: Duration) -> Self {
        Self { steps: 0, maximum }
    }

    pub fn next(&mut self) -> Duration {
        let factor = rand::rng().random_range(0.9..1.1);
        let delay = Duration::from_secs_f64(2f64.powi(self.steps.min(16) as i32) * factor);
        self.steps += 1;
        delay.min(self.maximum)
    }

    pub fn steps(&self) -> u32 {
        self.steps
    }
}

/// Selects the implementation used for encrypted connections. Has to run before the first one.
pub fn init_tls() {
    // The alternative to ring needs additional tools to build on Windows.
    #[allow(deprecated)]
    // fails if it was selected already, which is fine
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub fn random_string(alphabet: &[u8], length: usize) -> String {
    let mut rng = rand::rng();
    (0..length).map(|_| alphabet[rng.random_range(0..alphabet.len())] as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_grow_up_to_the_maximum() {
        let mut backoff = Backoff::new(Duration::from_secs(60));
        let delays: Vec<f64> = (0..40).map(|_| backoff.next().as_secs_f64()).collect();
        assert!((0.9..1.1).contains(&delays[0]) && (3.6..4.4).contains(&delays[2]));
        assert_eq!(delays[39], 60.0);
    }
}
