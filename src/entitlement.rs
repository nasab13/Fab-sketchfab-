use crate::url_parser::Provider;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// High-level classification of a 3D model's pricing and download availability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessKind {
    /// Detector disabled or status not evaluated; caller may proceed directly to API request.
    Unknown,
    /// Model is free and marked downloadable.
    FreeDownloadable,
    /// Model is a paid listing (requires ownership in the user's account library to download).
    PaidListing,
    /// Model is explicitly marked non-downloadable (viewer-only) by its author.
    RestrictedViewerOnly,
}

impl Default for AccessKind {
    fn default() -> Self {
        Self::Unknown
    }
}

/// Self-contained result of evaluating whether a model is free, paid, or downloadable.
/// Designed with safe defaults (`AccessKind::Unknown`) so the rest of the application works
/// identically even if the detector is disabled, bypassed, or replaced later.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetAccessStatus {
    pub kind: AccessKind,
    /// Display badge for UI/CLI (e.g. `"Free"`, `"USD 19.99"`, `"Viewer Only"`, `"Unchecked"`).
    pub price_or_access_label: String,
    /// Optional human-readable license label (e.g. `"CC Attribution"`, `"Standard"`).
    pub license_label: String,
    /// Raw numeric price if paid and known.
    pub price_amount: Option<f64>,
    /// ISO currency code if paid and known (e.g. `"USD"`).
    pub currency_code: Option<String>,
}

impl Default for AssetAccessStatus {
    fn default() -> Self {
        Self {
            kind: AccessKind::Unknown,
            price_or_access_label: "Unchecked".to_string(),
            license_label: "Unspecified".to_string(),
            price_amount: None,
            currency_code: None,
        }
    }
}

/// Pre-flight verdict returned before requesting download URLs from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreDownloadVerdict {
    /// Proceed with requesting download links from the official API.
    Proceed,
    /// Proceed, but attach an informational note (e.g. paid asset requires Library ownership).
    ProceedWithNote(String),
    /// Stop early before hitting `/download` because client-side precheck knows it is disabled.
    BlockEarly(String),
}

impl AssetAccessStatus {
    /// Whether UI/CLI should permit attempting the official download endpoint.
    /// Notice: `AccessKind::Unknown` and `AccessKind::PaidListing` both allow attempting the
    /// authenticated download request (since the user may own the paid listing in their Library,
    /// or the detector itself may be disabled).
    pub fn allows_download_attempt(&self, detector_enabled: bool) -> bool {
        if !detector_enabled {
            return true;
        }
        !matches!(self.kind, AccessKind::RestrictedViewerOnly)
    }

    /// Evaluates pre-download decision. When `detector_enabled == false`, always returns `Proceed`
    /// so removing or turning off this module never breaks the download pipeline.
    pub fn evaluate_pre_download(&self, detector_enabled: bool, title: &str) -> PreDownloadVerdict {
        if !detector_enabled {
            return PreDownloadVerdict::Proceed;
        }
        match self.kind {
            AccessKind::Unknown | AccessKind::FreeDownloadable => PreDownloadVerdict::Proceed,
            AccessKind::PaidListing => PreDownloadVerdict::ProceedWithNote(format!(
                "'{}' is a paid listing ({}); download requires it to be in your account Library.",
                title, self.price_or_access_label
            )),
            AccessKind::RestrictedViewerOnly => PreDownloadVerdict::BlockEarly(format!(
                "Model '{}' is marked as non-downloadable (Viewer Only) by its author.",
                title
            )),
        }
    }
}

/// Central entry point for detecting Sketchfab model free/paid/downloadable status from raw API JSON.
pub fn detect_sketchfab_access(model_json: &Value, detector_enabled: bool) -> AssetAccessStatus {
    if !detector_enabled {
        return AssetAccessStatus::default();
    }
    detect_sketchfab_access_impl(model_json)
}

/// Central entry point for detecting Fab listing free/paid status from raw `/i/listings/{uid}` JSON.
pub fn detect_fab_access(listing_json: &Value, detector_enabled: bool) -> AssetAccessStatus {
    if !detector_enabled {
        return AssetAccessStatus::default();
    }
    detect_fab_access_impl(listing_json)
}

/// Maps HTTP error codes from download endpoints into clear access/entitlement explanations.
/// Kept here so all free/paid/ownership messaging lives in one replaceable module.
pub fn explain_http_access_denial(
    provider: Provider,
    http_status: u16,
    detector_enabled: bool,
) -> Option<String> {
    if !detector_enabled {
        return None;
    }
    match (provider, http_status) {
        (Provider::Sketchfab, 403) => Some(
            "Access denied by Sketchfab (HTTP 403): This model is either disabled for download by its author or requires account entitlement."
                .to_string(),
        ),
        (Provider::Fab, 404) => Some(
            "Asset is not in your Fab Library (HTTP 404). Open the listing on fab.com, click 'Add to My Library' (or purchase it), then retry."
                .to_string(),
        ),
        (Provider::Fab, 403) => Some(
            "Fab returned HTTP 403 (rate-limited, or Fab Terms / Library entitlement not yet accepted on fab.com)."
                .to_string(),
        ),
        _ => None,
    }
}

#[cfg(feature = "entitlement-detector")]
fn detect_sketchfab_access_impl(json: &Value) -> AssetAccessStatus {
    let license_label = json
        .get("license")
        .and_then(|l| l.get("label").or_else(|| l.get("slug")))
        .and_then(Value::as_str)
        .unwrap_or("Standard / Unspecified")
        .to_string();

    let is_downloadable = json
        .get("isDownloadable")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    // Check if Sketchfab payload carries legacy/store price fields
    let store_price_cents = json.get("price").and_then(Value::as_f64).unwrap_or(0.0);

    if !is_downloadable {
        AssetAccessStatus {
            kind: AccessKind::RestrictedViewerOnly,
            price_or_access_label: "Not Downloadable (Viewer Only)".to_string(),
            license_label,
            price_amount: None,
            currency_code: None,
        }
    } else if store_price_cents > 0.0 {
        let dollars = store_price_cents / 100.0;
        AssetAccessStatus {
            kind: AccessKind::PaidListing,
            price_or_access_label: format!("USD {dollars:.2}"),
            license_label,
            price_amount: Some(dollars),
            currency_code: Some("USD".to_string()),
        }
    } else {
        AssetAccessStatus {
            kind: AccessKind::FreeDownloadable,
            price_or_access_label: "Free / Downloadable".to_string(),
            license_label,
            price_amount: Some(0.0),
            currency_code: None,
        }
    }
}

#[cfg(not(feature = "entitlement-detector"))]
fn detect_sketchfab_access_impl(_json: &Value) -> AssetAccessStatus {
    AssetAccessStatus::default()
}

#[cfg(feature = "entitlement-detector")]
fn detect_fab_access_impl(listing: &Value) -> AssetAccessStatus {
    let license_label = listing
        .get("licenses")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|l| l.get("name").or_else(|| l.get("slug")))
        .and_then(Value::as_str)
        .unwrap_or("Fab Standard License")
        .to_string();

    let explicit_free = listing.get("isFree").and_then(Value::as_bool);
    let starting_price_obj = listing.get("startingPrice");
    let raw_price = starting_price_obj
        .and_then(|p| p.get("price"))
        .and_then(Value::as_f64);
    let currency = starting_price_obj
        .and_then(|p| p.get("currencyCode"))
        .and_then(Value::as_str)
        .unwrap_or("USD")
        .to_string();

    let is_free = explicit_free.unwrap_or_else(|| raw_price.is_some_and(|v| v <= 0.0));

    if is_free {
        AssetAccessStatus {
            kind: AccessKind::FreeDownloadable,
            price_or_access_label: "Free".to_string(),
            license_label,
            price_amount: Some(0.0),
            currency_code: Some(currency),
        }
    } else if let Some(amount) = raw_price {
        AssetAccessStatus {
            kind: AccessKind::PaidListing,
            price_or_access_label: format!("{currency} {amount:.2}"),
            license_label,
            price_amount: Some(amount),
            currency_code: Some(currency),
        }
    } else {
        AssetAccessStatus {
            kind: AccessKind::PaidListing,
            price_or_access_label: "Paid / Library".to_string(),
            license_label,
            price_amount: None,
            currency_code: None,
        }
    }
}

#[cfg(not(feature = "entitlement-detector"))]
fn detect_fab_access_impl(_listing: &Value) -> AssetAccessStatus {
    AssetAccessStatus::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_sketchfab_free_vs_restricted_and_disabled_fallback() {
        let free_json = json!({
            "isDownloadable": true,
            "license": { "label": "CC Attribution" }
        });
        let st_free = detect_sketchfab_access(&free_json, true);
        assert_eq!(st_free.kind, AccessKind::FreeDownloadable);
        assert!(st_free.allows_download_attempt(true));

        let locked_json = json!({
            "isDownloadable": false
        });
        let st_locked = detect_sketchfab_access(&locked_json, true);
        assert_eq!(st_locked.kind, AccessKind::RestrictedViewerOnly);
        assert!(matches!(
            st_locked.evaluate_pre_download(true, "TestModel"),
            PreDownloadVerdict::BlockEarly(_)
        ));

        // When detector is disabled, returns Unknown and never blocks the pipeline!
        let st_disabled = detect_sketchfab_access(&locked_json, false);
        assert_eq!(st_disabled.kind, AccessKind::Unknown);
        assert_eq!(
            st_disabled.evaluate_pre_download(false, "TestModel"),
            PreDownloadVerdict::Proceed
        );
    }

    #[test]
    fn detects_fab_free_vs_paid_and_disabled_fallback() {
        let fab_free = json!({
            "isFree": true,
            "startingPrice": { "price": 0.0, "currencyCode": "USD" }
        });
        let st_free = detect_fab_access(&fab_free, true);
        assert_eq!(st_free.kind, AccessKind::FreeDownloadable);
        assert_eq!(st_free.price_or_access_label, "Free");

        let fab_paid = json!({
            "isFree": false,
            "startingPrice": { "price": 24.99, "currencyCode": "EUR" }
        });
        let st_paid = detect_fab_access(&fab_paid, true);
        assert_eq!(st_paid.kind, AccessKind::PaidListing);
        assert_eq!(st_paid.price_or_access_label, "EUR 24.99");
        assert!(matches!(
            st_paid.evaluate_pre_download(true, "CastlePack"),
            PreDownloadVerdict::ProceedWithNote(_)
        ));

        let st_off = detect_fab_access(&fab_paid, false);
        assert_eq!(st_off.kind, AccessKind::Unknown);
        assert!(st_off.allows_download_attempt(false));
    }
}
