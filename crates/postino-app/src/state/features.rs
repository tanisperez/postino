//! The built-in features that can be turned off in Settings (#316): plain state, read from and
//! written to the `[features.*]` tables of `settings.toml`, on telaio-app's switches.
//!
//! A feature that costs memory, threads or outside programs is a [`Feature`]. Off, it costs
//! nothing: the views check [`Features::enabled`] before they build anything for it (a tab, a
//! panel, a menu item, an action). Turning one off never changes the workspace's files.
//!
//! ```toml
//! [features.load_tests]
//! enabled = true
//!
//! [features.git]
//! enabled = false
//! ```

use gpui_kit::assets::IconName;
use rust_i18n::t;
use serde::ser::{Serialize, SerializeMap, Serializer};

/// The switches of the features, telaio-app's.
pub type Switches = telaio_app::features::Features<Feature>;

/// A feature that can be turned off. Every one is on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    /// Load tests: their tab, panel, palette action, menu items and history.
    LoadTests,
    /// OAuth 2.0: the Auth tab's OAuth type, the profiles and the tokens.
    OAuth,
    /// The `::: pre` and `::: post` scripts, and their tests.
    Scripts,
    /// The Git panel, history, comparer and branch. Off, Postino never runs `git`.
    Git,
}

impl Feature {
    /// In the order Settings lists them.
    pub const ALL: [Feature; 4] = [
        Feature::LoadTests,
        Feature::OAuth,
        Feature::Scripts,
        Feature::Git,
    ];
}

/// Its key, name, description, cost and icon, for telaio-app's switches and Settings cards.
impl telaio_app::features::Feature for Feature {
    const ALL: &'static [Feature] = &Feature::ALL;

    /// Its table in `settings.toml`.
    fn key(self) -> &'static str {
        match self {
            Feature::LoadTests => "load_tests",
            Feature::OAuth => "oauth",
            Feature::Scripts => "scripts",
            Feature::Git => "git",
        }
    }

    fn label(self) -> String {
        t!(format!("settings.features.{}.title", self.key())).into_owned()
    }

    fn description(self) -> String {
        t!(format!("settings.features.{}.description", self.key())).into_owned()
    }

    /// What having it on costs, for the pill of its card.
    fn cost(self) -> Option<String> {
        Some(t!(format!("settings.features.{}.cost", self.key())).into_owned())
    }

    fn icon(self) -> IconName {
        match self {
            Feature::LoadTests => IconName::Gauge,
            Feature::OAuth => IconName::KeyRound,
            Feature::Scripts => IconName::Code,
            Feature::Git => IconName::GitBranch,
        }
    }
}

/// The features of the settings: their switches.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Features {
    pub switches: Switches,
}

impl Features {
    /// Whether `feature` is on.
    pub fn enabled(&self, feature: Feature) -> bool {
        self.switches.enabled(feature)
    }

    /// Turns `feature` on or off.
    pub fn set(&mut self, feature: Feature, on: bool) {
        self.switches.set(feature, on);
    }

    /// Reads the `[features]` table of `settings.toml`, `table` being the whole file. A feature
    /// missing, or a field of the wrong type, keeps its default.
    pub fn parse(table: Option<&toml::Table>) -> Features {
        let features = table
            .and_then(|table| table.get("features"))
            .and_then(toml::Value::as_table);
        Features {
            switches: Switches::parse(|key| {
                features
                    .and_then(|features| features.get(key))
                    .and_then(toml::Value::as_table)
                    .and_then(|entry| entry.get("enabled"))
                    .and_then(toml::Value::as_bool)
            }),
        }
    }
}

/// `[features.<key>] enabled = ...`.
impl Serialize for Features {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(Feature::ALL.len()))?;
        for feature in Feature::ALL {
            let mut entry = toml::Table::new();
            entry.insert("enabled".into(), self.enabled(feature).into());
            map.serialize_entry(telaio_app::features::Feature::key(feature), &entry)?;
        }
        map.end()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Features {
        let table: toml::Table = text.parse().expect("valid TOML");
        Features::parse(Some(&table))
    }

    #[test]
    fn every_feature_is_on_by_default() {
        let features = Features::default();
        assert!(
            Feature::ALL
                .iter()
                .all(|feature| features.enabled(*feature))
        );
        assert_eq!(parse(""), features);
    }

    #[test]
    fn reads_the_switch_of_each_table() {
        let features = parse("[features.git]\nenabled = false\n[features.oauth]\nenabled = true\n");
        assert!(!features.enabled(Feature::Git));
        assert!(features.enabled(Feature::OAuth));
        assert!(features.enabled(Feature::LoadTests));
    }

    #[test]
    fn a_value_of_the_wrong_type_keeps_the_default() {
        let features = parse("[features.scripts]\nenabled = \"no\"\n");
        assert!(features.enabled(Feature::Scripts));
    }

    #[test]
    fn writes_a_table_per_feature_that_reads_back() {
        let mut features = Features::default();
        features.set(Feature::LoadTests, false);
        let text = toml::to_string(&std::collections::BTreeMap::from([("features", &features)]))
            .expect("serializes");
        assert!(text.contains("[features.load_tests]\nenabled = false"));
        assert_eq!(parse(&text), features);
    }
}
