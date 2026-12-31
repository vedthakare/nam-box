//! Measures how far one render is from another.

use std::fmt;

/// How far a render is from its reference.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Comparison {
    /// Largest absolute difference of any one sample.
    pub max_sample_error: f64,
    /// Error energy over reference energy.
    pub error_to_signal: f64,
    /// Largest absolute sample of the reference.
    pub reference_peak: f64,
}

/// Compare `actual` with `reference`. `None` if their lengths differ.
pub fn compare(reference: &[f32], actual: &[f32]) -> Option<Comparison> {
    if reference.len() != actual.len() {
        return None;
    }
    let (mut max_sample_error, mut reference_peak) = (0.0f64, 0.0f64);
    let (mut error, mut signal) = (0.0f64, 0.0f64);
    for (&r, &a) in reference.iter().zip(actual) {
        let (r, a) = (f64::from(r), f64::from(a));
        // A NaN or infinity on either side counts as infinitely wrong.
        let difference = if (r - a).is_finite() {
            (r - a).abs()
        } else {
            f64::INFINITY
        };
        max_sample_error = max_sample_error.max(difference);
        reference_peak = reference_peak.max(r.abs());
        error += difference * difference;
        signal += r * r;
    }
    let error_to_signal = if error == 0.0 {
        0.0
    } else if error.is_infinite() {
        f64::INFINITY
    } else {
        error / signal
    };
    Some(Comparison {
        max_sample_error,
        error_to_signal,
        reference_peak,
    })
}

impl Comparison {
    /// Whether the renders are the same apart from rounding: error at least 90 dB below
    /// the signal, and no sample off by more than 1e-4 (times the reference's peak where
    /// that is above 1). reference/README.md shows how the 90 dB was chosen.
    pub fn is_match(&self) -> bool {
        self.error_to_signal <= 1e-9 && self.max_sample_error <= 1e-4 * self.reference_peak.max(1.0)
    }
}

impl fmt::Display for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "max sample error {:.2e}, error-to-signal {:.2e}, reference peak {:.3}",
            self.max_sample_error, self.error_to_signal, self.reference_peak
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_a_known_error() {
        let result = compare(&[3.0, -4.0], &[3.0, -4.5]).unwrap();
        assert_eq!(result.max_sample_error, 0.5);
        assert_eq!(result.error_to_signal, 0.25 / 25.0);
        assert_eq!(result.reference_peak, 4.0);
    }

    #[test]
    fn identical_silence_has_no_error() {
        assert_eq!(compare(&[0.0; 4], &[0.0; 4]).unwrap().error_to_signal, 0.0);
    }

    #[test]
    fn noise_over_silence_is_infinitely_wrong() {
        assert_eq!(
            compare(&[0.0], &[0.1]).unwrap().error_to_signal,
            f64::INFINITY
        );
    }

    #[test]
    fn a_nan_is_never_a_match() {
        let result = compare(&[0.5, 0.5], &[f32::NAN, 0.5]).unwrap();
        assert_eq!(result.max_sample_error, f64::INFINITY);
        assert_eq!(result.error_to_signal, f64::INFINITY);
    }

    #[test]
    fn a_match_allows_rounding_but_not_an_audible_difference() {
        let reference = [0.5f32; 100];
        let off_by = |error: f32| compare(&reference, &reference.map(|r| r + error)).unwrap();
        assert!(off_by(1e-5).is_match());
        assert!(!off_by(5e-5).is_match());
    }

    #[test]
    fn one_bad_sample_in_a_long_file_is_not_a_match() {
        let reference = vec![1.0f32; 100_000];
        let mut actual = reference.clone();
        actual[500] += 2e-4;
        let result = compare(&reference, &actual).unwrap();
        assert!(result.error_to_signal < 1e-9 && !result.is_match());
    }

    #[test]
    fn different_lengths_cannot_be_compared() {
        assert_eq!(compare(&[0.0], &[0.0, 0.0]), None);
    }
}
