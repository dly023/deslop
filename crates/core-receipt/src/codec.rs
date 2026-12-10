//! JSON serialization and backward-compatible deserialization for `VerificationReceipt`.

use core_contract::types::VerificationReceipt;

/// Serializes `VerificationReceipt` to pretty JSON.
///
/// # Errors
/// Returns a diagnostic message if JSON formatting fails unexpectedly.
pub fn receipt_to_json(receipt: &VerificationReceipt) -> Result<String, String> {
    serde_json::to_string_pretty(receipt)
        .map(|s| format!("{s}\n"))
        .map_err(|err| format!("Failed serializing receipt JSON: {err}."))
}

/// Parses a `VerificationReceipt` from JSON text.
///
/// # Errors
/// Returns a clear diagnostic when required receipt fields are missing or malformed.
pub fn receipt_from_json(raw: &str) -> Result<VerificationReceipt, String> {
    serde_json::from_str(raw).map_err(|err| format!("Receipt JSON is invalid: {err}"))
}
