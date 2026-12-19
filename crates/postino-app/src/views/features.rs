//! The built-in features that can be turned off (#316): the hooks of each feature and the
//! Features page of Settings, on telaio-app's `features` (the hooks trait, the registry that
//! calls them and the cards), as ted.
//!
//! A feature is a type implementing [`FeatureHooks`]. Its switch in Settings calls
//! [`AppView::set_feature`], which saves the setting and then runs `enable` or `disable`: off, a
//! feature drops everything it built (its tabs, its tokens, the repository state), so it costs
//! nothing. Everything else asks [`AppView::feature_on`] before it shows a button, lists an
//! action or runs something. The workspace's files never change.
//!
//! The example of Git, step by step:
//!
//! 1. Its switch goes off: `disable` forgets the repository and closes the diff and log tabs.
//! 2. The rail, the palette, the status bar and Settings stop showing Git.
//! 3. A workspace opens: no `git` runs.
//! 4. Its switch goes on: `enable` detects git and reads the workspace's repository.

use gpui_kit::*;
use rust_i18n::t;
use telaio_app::features::{self, FeatureHooks, FeatureRegistry};

use super::root::AppView;
use crate::state;
use crate::state::features::{Feature, Features};
use crate::state::navigation::NavSection;
use crate::state::settings::Settings;
use crate::theme::Palette;

/// Load tests: off, their tabs close (stopping their runs) and the panel goes.
struct LoadTestsFeature;

impl FeatureHooks<AppView> for LoadTestsFeature {
    fn disable(&self, view: &mut AppView, _: &mut Window, cx: &mut Context<AppView>) {
        view.leave_rail_section(NavSection::LoadTests);
        let ids: Vec<String> = view
            .state
            .tabs
            .open_tabs()
            .iter()
            .filter(|tab| tab.load_test().is_some())
            .map(|tab| tab.id.clone())
            .collect();
        view.close_tabs_by_id(&ids, cx);
    }
}

/// OAuth 2.0: off, the tokens in memory and a sign-in in progress are dropped.
struct OAuthFeature;

impl FeatureHooks<AppView> for OAuthFeature {
    fn disable(&self, view: &mut AppView, _: &mut Window, cx: &mut Context<AppView>) {
        view.drop_oauth(cx);
    }
}

/// Scripts: nothing to build, a QuickJS runtime is made per run. Off, sends skip them.
struct ScriptsFeature;

impl FeatureHooks<AppView> for ScriptsFeature {}

/// Git: the panel, the history, the comparer and the branch. Off, Postino never runs `git`.
struct GitFeature;

impl FeatureHooks<AppView> for GitFeature {
    fn enable(&self, view: &mut AppView, _: &mut Window, cx: &mut Context<AppView>) {
        view.refresh_git_branch();
        view.detect_git(cx);
    }

    fn disable(&self, view: &mut AppView, _: &mut Window, cx: &mut Context<AppView>) {
        view.drop_git(cx);
    }
}

/// The hooks of each feature.
impl FeatureRegistry<AppView> for Feature {
    fn hooks(self) -> &'static dyn FeatureHooks<AppView> {
        match self {
            Feature::LoadTests => &LoadTestsFeature,
            Feature::OAuth => &OAuthFeature,
            Feature::Scripts => &ScriptsFeature,
            Feature::Git => &GitFeature,
        }
    }
}

impl AppView {
    /// Whether `feature` is on.
    pub(crate) fn feature_on(&self, feature: Feature) -> bool {
        self.state.settings.features.enabled(feature)
    }

    /// Turns `feature` on or off, saves it and runs its hook.
    pub(crate) fn set_feature(
        &mut self,
        feature: Feature,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.feature_on(feature) == on {
            return;
        }
        self.state.settings.features.set(feature, on);
        self.apply_settings_live(window, cx);
        features::toggle(feature, on, self, window, cx);
        cx.notify();
    }

    /// Runs the hooks of every feature that `before` had otherwise than now, after a reset of
    /// the settings.
    pub(crate) fn apply_feature_changes(
        &mut self,
        before: &Features,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.state.settings.features.switches.clone();
        features::apply_changes(&before.switches, &now, self, window, cx);
    }

    /// Shows the Collections section instead of `section`, when `section` is the one showing.
    pub(crate) fn leave_rail_section(&mut self, section: NavSection) {
        if self.nav.section() == section {
            self.nav.click(NavSection::Collections);
        }
    }

    /// Closes the tabs with `ids`, with nothing to save in them (load tests, diffs, the log).
    pub(crate) fn close_tabs_by_id(&mut self, ids: &[String], cx: &mut Context<Self>) {
        for id in ids {
            if let Some(index) = self.state.tabs.index_of(id) {
                self.close_tab(index, cx);
            }
        }
    }

    /// OAuth was turned off: forgets every token and a sign-in waiting in the browser.
    fn drop_oauth(&mut self, cx: &mut Context<Self>) {
        self.cancel_sign_in(cx);
        self.oauth.store = std::sync::Arc::new(postino_oauth::MemoryStore::default());
        self.oauth.reset();
        cx.notify();
    }

    /// Git was turned off: forgets the repository and closes the diff, comparer and log tabs.
    fn drop_git(&mut self, cx: &mut Context<Self>) {
        self.git.update(cx, |git, cx| git.clear(cx));
        self.git_branch = None;
        self.leave_rail_section(NavSection::SourceControl);
        let ids: Vec<String> = self
            .state
            .tabs
            .open_tabs()
            .iter()
            .filter(|tab| matches!(tab.kind, state::TabKind::Diff(_) | state::TabKind::Log))
            .map(|tab| tab.id.clone())
            .collect();
        self.close_tabs_by_id(&ids, cx);
        self.git_diff = None;
        self.request_diff = None;
        self.git_history = None;
        if self.settings_category == state::settings::SettingsCategory::Git {
            self.settings_category = state::settings::SettingsCategory::Features;
        }
        cx.notify();
    }
}

/// The Features page of Settings: one card per feature.
pub(super) fn features_sections(
    weak: WeakEntity<AppView>,
    palette: &Palette,
    settings: &Settings,
) -> Vec<AnyElement> {
    features::features_page(
        &settings.features.switches,
        t!("settings.features.intro").into_owned(),
        |_| Vec::new(),
        move |feature, on, window, cx| {
            let _ = weak.update(cx, |view, cx| view.set_feature(feature, on, window, cx));
        },
        palette,
    )
}
