//! Explicit, single-attempt data flow from completed step observations.
use airstrike_model::Labels;
mod routes;
pub use routes::step_inputs;

/// Maximum sanitized UTF-8 stdout admitted from one earlier step.
pub const MAX_STEP_OUTPUT_BYTES: usize = 8 * 1024;
/// Aggregate bound on all earlier outputs captured for one operation.
pub const MAX_STEP_INPUT_BYTES: usize = 32 * 1024;

/// Preserve accepted bytes exactly. Never forward incomplete or masked data as
/// if it were the requested response. Error messages contain no payload text.
pub fn validate_outputs(outputs: &Labels) -> Result<(), String> {
    let mut remaining = MAX_STEP_INPUT_BYTES;
    for value in outputs.values() {
        if value.len() > MAX_STEP_OUTPUT_BYTES {
            return Err("A step output exceeds 8 KiB".into());
        }
        remaining = remaining
            .checked_sub(value.len())
            .ok_or("Captured step outputs exceed 32 KiB")?;
        if value.trim().is_empty()
            || value.to_ascii_lowercase().contains("[redacted]")
            || value
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(
                "A required step output is empty, masked or contains control characters".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_output_bytes_and_never_expose_the_input_in_errors() {
        for bad in [" ", "hello\u{7f}", "bearer [REDACTED]", &"é".repeat(4097)] {
            let data = Labels::from([("prior".into(), bad.into())]);
            let error = validate_outputs(&data).unwrap_err();
            if !bad.trim().is_empty() {
                assert!(!error.contains(bad));
            }
        }
        let mut data: Labels = (0..4).map(|i| (i.to_string(), "x".repeat(8192))).collect();
        assert!(validate_outputs(&data).is_ok());
        data.insert("extra".into(), "x".into());
        assert!(validate_outputs(&data).is_err());
        let safe = Labels::from([("prior".into(), "one\n\ttwo\r\n".into())]);
        assert!(validate_outputs(&safe).is_ok());
    }
}
