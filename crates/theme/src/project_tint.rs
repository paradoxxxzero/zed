//! Per-window "project tint": a subtle, perceptually uniform shift applied to
//! the window chrome (title bar, tab bar, status bar, docks, borders) so that
//! windows for different projects are easy to tell apart.
//!
//! A tinted copy of the theme is derived once per (theme, tint) pair and stored
//! per window. While a window is being updated or drawn, `cx.theme()` returns
//! that window's copy, so no call site needs to know about tinting and nothing
//! is computed while painting. Only surfaces and borders are tinted,
//! including the editor and terminal backgrounds, interactive elements,
//! scrollbars and guides. Foreground content (text,
//! syntax, diagnostics, git, terminal ANSI colors, players) never is.

use std::sync::Arc;

use collections::HashMap;
use gpui::{App, Global, Hsla, Window, WindowId};

use crate::{
    Appearance, GlobalTheme, Oklab, Oklch, Theme, ThemeColors, ThemeStyles, hsla_to_oklab,
    oklch_to_hsla,
};

/// OKLCh chroma that a color is pulled toward at a strength of `1.0`.
const TARGET_CHROMA: f32 = 0.15;
/// Light surfaces show chroma much more readily than dark ones.
const LIGHT_APPEARANCE_STRENGTH_SCALE: f32 = 0.75;

/// A project tint, expressed as a hue and a blend strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectTint {
    /// Hue as a fraction of a full turn, in `0.0..1.0`.
    pub hue: f32,
    /// How strongly surfaces are pulled toward the hue, in `0.0..=1.0`.
    pub strength: f32,
}

impl ProjectTint {
    fn hue_degrees(&self) -> f32 {
        self.hue.rem_euclid(1.0) * 360.
    }
}

fn tint_color(color: Hsla, tint: ProjectTint, strength: f32) -> Hsla {
    let source = hsla_to_oklab(color);
    let hue_radians = tint.hue_degrees().to_radians();
    let target = Oklab {
        l: source.l,
        a: TARGET_CHROMA * hue_radians.cos(),
        b: TARGET_CHROMA * hue_radians.sin(),
    };
    let a = source.a + (target.a - source.a) * strength;
    let b = source.b + (target.b - source.b) * strength;
    // Lightness is kept as is so that contrast against foreground colors is
    // preserved.
    oklch_to_hsla(
        Oklch {
            l: source.l,
            chroma: a.hypot(b),
            hue: b.atan2(a).to_degrees().rem_euclid(360.),
        },
        color.a,
    )
}

impl ThemeColors {
    /// Returns a copy of these colors with window surfaces tinted.
    ///
    /// The same input color always maps to the same output color, so surfaces
    /// that are meant to blend into the editor (such as the active tab) still
    /// match it after tinting.
    pub fn with_project_tint(&self, tint: ProjectTint, appearance: Appearance) -> ThemeColors {
        let scale = match appearance {
            Appearance::Dark => 1.,
            Appearance::Light => LIGHT_APPEARANCE_STRENGTH_SCALE,
        };
        let strength = (tint.strength.clamp(0., 1.)) * scale;
        let mut colors = self.clone();
        if strength <= 0. {
            return colors;
        }

        let apply = |color: &mut Hsla| *color = tint_color(*color, tint, strength);
        apply(&mut colors.background);
        apply(&mut colors.surface_background);
        apply(&mut colors.elevated_surface_background);
        apply(&mut colors.title_bar_background);
        apply(&mut colors.title_bar_inactive_background);
        apply(&mut colors.status_bar_background);
        apply(&mut colors.toolbar_background);
        apply(&mut colors.tab_bar_background);
        apply(&mut colors.tab_inactive_background);
        apply(&mut colors.tab_active_background);
        apply(&mut colors.panel_background);
        apply(&mut colors.panel_overlay_background);
        apply(&mut colors.panel_overlay_hover);
        apply(&mut colors.scrollbar_track_background);
        apply(&mut colors.scrollbar_track_border);
        apply(&mut colors.editor_background);
        apply(&mut colors.editor_gutter_background);
        apply(&mut colors.editor_subheader_background);
        apply(&mut colors.editor_active_line_background);
        apply(&mut colors.editor_highlighted_line_background);
        apply(&mut colors.terminal_background);
        apply(&mut colors.terminal_ansi_background);
        apply(&mut colors.element_background);
        apply(&mut colors.element_hover);
        apply(&mut colors.element_active);
        apply(&mut colors.element_selected);
        apply(&mut colors.element_disabled);
        apply(&mut colors.ghost_element_background);
        apply(&mut colors.ghost_element_hover);
        apply(&mut colors.ghost_element_active);
        apply(&mut colors.ghost_element_selected);
        apply(&mut colors.ghost_element_disabled);
        apply(&mut colors.border_disabled);
        apply(&mut colors.scrollbar_thumb_background);
        apply(&mut colors.scrollbar_thumb_hover_background);
        apply(&mut colors.scrollbar_thumb_active_background);
        apply(&mut colors.scrollbar_thumb_border);
        apply(&mut colors.minimap_thumb_background);
        apply(&mut colors.minimap_thumb_hover_background);
        apply(&mut colors.minimap_thumb_active_background);
        apply(&mut colors.minimap_thumb_border);
        apply(&mut colors.panel_indent_guide);
        apply(&mut colors.panel_indent_guide_hover);
        apply(&mut colors.panel_indent_guide_active);
        apply(&mut colors.editor_indent_guide);
        apply(&mut colors.editor_indent_guide_active);
        apply(&mut colors.editor_wrap_guide);
        apply(&mut colors.border);
        apply(&mut colors.border_variant);
        apply(&mut colors.pane_group_border);
        colors
    }
}

struct TintedColors {
    tint: ProjectTint,
    base_theme: Arc<Theme>,
    theme: Arc<Theme>,
}

impl Theme {
    /// Returns a copy of this theme with window surfaces tinted.
    pub fn with_project_tint(&self, tint: ProjectTint) -> Theme {
        Theme {
            id: self.id.clone(),
            name: self.name.clone(),
            appearance: self.appearance,
            styles: ThemeStyles {
                colors: self.styles.colors.with_project_tint(tint, self.appearance),
                ..self.styles.clone()
            },
        }
    }
}

/// Only present while at least one window is tinted, so that `cx.theme()`
/// costs a single failed global lookup when the feature is unused.
#[derive(Default)]
struct WindowTints {
    windows: HashMap<WindowId, TintedColors>,
}

impl Global for WindowTints {}

struct ObservingWindowCloses;

impl Global for ObservingWindowCloses {}

fn remove_window_tint(window_id: WindowId, cx: &mut App) -> bool {
    if !cx.has_global::<WindowTints>() {
        return false;
    }
    let tints = cx.global_mut::<WindowTints>();
    let removed = tints.windows.remove(&window_id).is_some();
    if tints.windows.is_empty() {
        cx.remove_global::<WindowTints>();
    }
    removed
}

/// Sets, or with `None` clears, the project tint of a window. Returns whether
/// anything changed, in which case the window should be refreshed.
///
/// Call this again after the active theme changes to re-derive the colors.
pub fn set_window_tint(window: &Window, tint: Option<ProjectTint>, cx: &mut App) -> bool {
    let window_id = window.window_handle().window_id();
    let Some(tint) = tint else {
        return remove_window_tint(window_id, cx);
    };
    let theme = GlobalTheme::theme(cx).clone();

    if !cx.has_global::<ObservingWindowCloses>() {
        cx.set_global(ObservingWindowCloses);
        cx.on_window_closed(|cx, window_id| {
            remove_window_tint(window_id, cx);
        })
        .detach();
    }
    if !cx.has_global::<WindowTints>() {
        cx.set_global(WindowTints::default());
    }

    let tints = cx.global_mut::<WindowTints>();
    if let Some(existing) = tints.windows.get(&window_id)
        && existing.tint == tint
        && Arc::ptr_eq(&existing.base_theme, &theme)
    {
        return false;
    }

    let tinted_theme = Arc::new(theme.with_project_tint(tint));
    tints.windows.insert(
        window_id,
        TintedColors {
            tint,
            base_theme: theme,
            theme: tinted_theme,
        },
    );
    true
}

/// Provides access to a window's project tint.
pub trait WindowProjectTint {
    /// Returns the project tint applied to this window, if any.
    fn project_tint(&self, cx: &App) -> Option<ProjectTint>;
}

/// The tinted theme of the window currently being updated, if it has one and
/// it is still derived from the active theme.
pub(crate) fn updating_window_theme(cx: &App) -> Option<&Arc<Theme>> {
    let tints = cx.try_global::<WindowTints>()?;
    let entry = tints.windows.get(&cx.updating_window_id()?)?;
    Arc::ptr_eq(&entry.base_theme, GlobalTheme::theme(cx)).then_some(&entry.theme)
}

impl WindowProjectTint for Window {
    fn project_tint(&self, cx: &App) -> Option<ProjectTint> {
        let tints = cx.try_global::<WindowTints>()?;
        let entry = tints.windows.get(&self.window_handle().window_id())?;
        Some(entry.tint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsla_to_oklch;

    fn tint(hue: f32, strength: f32) -> ProjectTint {
        ProjectTint { hue, strength }
    }

    #[test]
    fn test_zero_strength_is_identity() {
        let colors = ThemeColors::dark();
        assert_eq!(
            colors.with_project_tint(tint(0.3, 0.), Appearance::Dark),
            colors
        );
    }

    #[test]
    fn test_tint_preserves_lightness_and_leaves_content_alone() {
        let colors = ThemeColors::dark();
        let tinted = colors.with_project_tint(tint(0.6, 0.3), Appearance::Dark);

        let before = hsla_to_oklch(colors.panel_background);
        let after = hsla_to_oklch(tinted.panel_background);
        assert!((before.l - after.l).abs() < 0.02);
        assert!(after.chroma > before.chroma);

        assert_ne!(
            tinted.panel_overlay_background,
            colors.panel_overlay_background
        );
        assert_ne!(tinted.panel_overlay_hover, colors.panel_overlay_hover);

        assert_eq!(tinted.text, colors.text);
        assert_eq!(tinted.terminal_ansi_red, colors.terminal_ansi_red);
    }

    #[test]
    fn test_tint_moves_hue_toward_target() {
        let mut colors = ThemeColors::dark();
        colors.panel_background = gpui::hsla(0., 0., 0.4, 1.);
        let tinted = colors.with_project_tint(tint(0.6, 0.5), Appearance::Dark);
        let hue = hsla_to_oklch(tinted.panel_background).hue;
        assert!((hue - 216.).abs() < 6., "hue was {hue}");
    }

    #[test]
    fn test_editor_matching_fields_stay_matching() {
        let mut colors = ThemeColors::dark();
        colors.tab_active_background = colors.editor_background;
        let tinted = colors.with_project_tint(tint(0.6, 0.5), Appearance::Dark);
        assert_ne!(tinted.editor_background, colors.editor_background);
        assert_eq!(tinted.tab_active_background, tinted.editor_background);
    }

    #[test]
    fn test_light_appearance_is_tinted_less() {
        let colors = ThemeColors::light();
        let light = colors.with_project_tint(tint(0.1, 0.5), Appearance::Light);
        let dark = colors.with_project_tint(tint(0.1, 0.5), Appearance::Dark);
        assert!(
            hsla_to_oklch(light.panel_background).chroma
                < hsla_to_oklch(dark.panel_background).chroma
        );
    }
}
