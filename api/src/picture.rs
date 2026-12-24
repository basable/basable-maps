//! What every picture request shares, whichever door it came through: the
//! look as JSON text, and the markers.

use basable_core::AppError;

/// The look document from its JSON text; empty is the default look,
/// which the renderer knows as `null`.
pub(crate) fn look(json: &str) -> Result<serde_json::Value, AppError> {
    if json.trim().is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_str(json).map_err(|e| AppError::invalid_argument(format!("the look is not JSON: {e}")))
}

/// A marker from its parts, an empty one meaning "not given".
pub(crate) fn marker(lon: f64, lat: f64, color: &str, icon: &str, label: &str) -> messages::Marker {
    let given = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
    messages::Marker {
        lon,
        lat,
        // A colour in a query string often comes without its `#`, which
        // would otherwise have to be written `%23`.
        color: given(color).map(|c| if c.starts_with('#') { c } else { format!("#{c}") }),
        icon: given(icon),
        label: given(label),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_and_a_marker_are_read() {
        assert!(look("  ").unwrap().is_null());
        assert_eq!(look(r#"{"preset":"dark"}"#).unwrap()["preset"], "dark");
        assert!(look("{").is_err());
        let m = marker(4.9, 52.37, "0066cc", " cafe ", "");
        assert_eq!(m.color.as_deref(), Some("#0066cc"));
        assert_eq!(m.icon.as_deref(), Some("cafe"));
        assert_eq!(m.label, None);
        assert_eq!(marker(0.0, 0.0, "#abc", "", "").color.as_deref(), Some("#abc"));
    }
}
