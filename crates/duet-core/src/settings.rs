use crate::models::DuetSettings;
use crate::paths::settings_path;

pub const IDLE_REFRESH_INTERVAL_SECS: u64 = 1800;

pub(crate) fn fixed_idle_refresh_interval_secs() -> u64 {
    IDLE_REFRESH_INTERVAL_SECS
}

pub(crate) fn default_agy_sidecar_fast_quota() -> bool {
    true
}

pub fn load_settings() -> DuetSettings {
    let path = settings_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return DuetSettings::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_settings(settings: &DuetSettings) -> anyhow::Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings)?;
    std::fs::write(path, json)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_accept_legacy_intervals_and_keep_notification_preferences() {
        for raw in [
            r#"{"alertThresholds":[12.5],"notificationsEnabled":false}"#,
            r#"{"refreshIntervalSecs":0,"alertThresholds":[12.5],"notificationsEnabled":false}"#,
            r#"{"refresh_interval_secs":7200,"alert_thresholds":[12.5],"notifications_enabled":false}"#,
            r#"{"refreshIntervalSecs":60,"refresh_interval_secs":3600,"alertThresholds":[12.5],"notificationsEnabled":false}"#,
        ] {
            let settings: DuetSettings = serde_json::from_str(raw).unwrap();
            assert_eq!(settings.refresh_interval_secs, IDLE_REFRESH_INTERVAL_SECS);
            assert_eq!(settings.alert_thresholds, vec![12.5]);
            assert!(!settings.notifications_enabled);
            assert!(settings.agy_sidecar_fast_quota);
            assert!(!settings.agy_auto_network);
            assert_eq!(
                serde_json::to_value(&settings).unwrap()["refreshIntervalSecs"],
                IDLE_REFRESH_INTERVAL_SECS
            );
            assert_eq!(
                serde_json::to_value(&settings).unwrap()["agySidecarFastQuota"],
                true
            );
        }

        let disabled: DuetSettings = serde_json::from_str(
            r#"{"alertThresholds":[20],"notificationsEnabled":true,"agySidecarFastQuota":false}"#,
        )
        .unwrap();
        assert!(!disabled.agy_sidecar_fast_quota);
    }
}
