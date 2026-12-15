use super::{ExportMemory, Preferences, PreferencesTab};
use crate::graphics::{self, Graphics};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Units,
    Numbers,
    Files,
    NewModels,
    FeatureTree,
    VersionHistory,
    Exports,
    Cloud,
    Assistant,
    Keyboard,
    Tips,
    SavingOnWindows,
    Theme,
    Colours,
    Interface,
    InTheView,
    RenderedView,
    NavigationView,
    Input,
    Movement,
    SketchEditing,
    SketchInference,
    SketchStart,
    GraphicsDisplay,
    GraphicsQuality,
    GraphicsAdapter,
}

impl Section {
    pub const ALL: [Self; 26] = [
        Self::Units,
        Self::Numbers,
        Self::Files,
        Self::NewModels,
        Self::FeatureTree,
        Self::VersionHistory,
        Self::Exports,
        Self::Cloud,
        Self::Assistant,
        Self::Keyboard,
        Self::Tips,
        Self::SavingOnWindows,
        Self::Theme,
        Self::Colours,
        Self::Interface,
        Self::InTheView,
        Self::RenderedView,
        Self::NavigationView,
        Self::Input,
        Self::Movement,
        Self::SketchEditing,
        Self::SketchInference,
        Self::SketchStart,
        Self::GraphicsDisplay,
        Self::GraphicsQuality,
        Self::GraphicsAdapter,
    ];

    pub fn tab(self) -> PreferencesTab {
        match self {
            Self::Units
            | Self::Numbers
            | Self::Files
            | Self::NewModels
            | Self::FeatureTree
            | Self::VersionHistory
            | Self::Exports
            | Self::Cloud
            | Self::Assistant
            | Self::Keyboard
            | Self::Tips
            | Self::SavingOnWindows => PreferencesTab::General,
            Self::Theme
            | Self::Colours
            | Self::Interface
            | Self::InTheView
            | Self::RenderedView => PreferencesTab::Appearance,
            Self::NavigationView | Self::Input | Self::Movement => PreferencesTab::Navigation,

            Self::SketchEditing | Self::SketchInference | Self::SketchStart => {
                PreferencesTab::Sketching
            }

            Self::GraphicsDisplay | Self::GraphicsQuality | Self::GraphicsAdapter => {
                PreferencesTab::Graphics
            }
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Units => "units",
            Self::Numbers => "numbers",
            Self::Files => "files",
            Self::NewModels => "new-models",
            Self::FeatureTree => "feature-tree",
            Self::VersionHistory => "version-history",
            Self::Exports => "exports",
            Self::Cloud => "cloud",
            Self::Assistant => "assistant",
            Self::Keyboard => "keyboard",
            Self::Tips => "tips",
            Self::SavingOnWindows => "saving-on-windows",
            Self::Theme => "theme",
            Self::Colours => "colours",
            Self::Interface => "interface",
            Self::InTheView => "in-the-view",
            Self::RenderedView => "rendered-view",
            Self::NavigationView => "navigation-view",
            Self::Input => "navigation-input",
            Self::Movement => "navigation",
            Self::SketchEditing => "sketch-editing",
            Self::SketchInference => "sketch-inference",
            Self::SketchStart => "sketch-start",
            Self::GraphicsDisplay => "graphics-display",
            Self::GraphicsQuality => "graphics-quality",
            Self::GraphicsAdapter => "graphics-adapter",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Units => "Units",
            Self::Numbers => "Numbers",
            Self::Files => "Starting and recent files",
            Self::NewModels => "New models",
            Self::FeatureTree => "Feature tree",
            Self::VersionHistory => "Version history",
            Self::Exports => "Exports",
            Self::Cloud => "Cloud",
            Self::Assistant => "AI assistant",
            Self::Keyboard => "Keyboard",
            Self::Tips => "Tips",
            Self::SavingOnWindows => "Saving on Windows",
            Self::Theme => "Theme",
            Self::Colours => "Colours",
            Self::Interface => "Interface",
            Self::InTheView => "In the 3D view",
            Self::RenderedView => "Rendered view",
            Self::NavigationView => "View",
            Self::Input => "Input",
            Self::Movement => "Movement",
            Self::SketchEditing => "Editing a sketch",
            Self::SketchInference => "Constraints drawing infers",
            Self::SketchStart => "On when caditor starts",
            Self::GraphicsDisplay => "Display",
            Self::GraphicsQuality => "Quality",
            Self::GraphicsAdapter => "Graphics adapter",
        }
    }

    fn words(self) -> &'static [&'static str] {
        match self {
            Self::Units => &[
                "length",
                "angle",
                "millimetres",
                "centimetres",
                "metres",
                "micrometres",
                "degrees",
                "radians",
            ],
            Self::Numbers => &[
                "decimal places",
                "precision",
                "rounding",
                "trailing zeros",
                "readouts",
            ],
            Self::Files => &[
                "at startup",
                "open the last model",
                "recent files",
                "start",
                "start card",
                "empty model",
                "home",
                "home screen",
            ],
            Self::NewModels => &["start from", "template", "new model"],
            Self::FeatureTree => &[
                "double-click",
                "rename",
                "edit",
                "new bodies",
                "separate pieces",
                "a body each",
            ],
            Self::VersionHistory => &[
                "versions",
                "old versions",
                "retention",
                "thinning",
                "file size",
                "saving",
            ],
            Self::Exports => &[
                "export",
                "remember",
                "folder",
                "format",
                "stl",
                "3mf",
                "step",
                "dxf",
                "svg",
                "image",
                "slicer",
                "orcaslicer",
                "3d print",
            ],
            Self::Cloud => &[
                "fusion",
                "fusion 360",
                "autodesk",
                "onshape",
                "sign in",
                "projects",
                "import",
                "home",
                "turn off",
                "opt out",
                "client id",
                "account",
            ],
            Self::Assistant => &[
                "ai",
                "assistant",
                "chat",
                "claude",
                "anthropic",
                "gemini",
                "google",
                "gpt",
                "openai",
                "codex",
                "mcp",
                "api key",
                "cli",
                "ollama",
                "model",
                "endpoint",
            ],
            Self::Keyboard => &["shortcuts", "keys", "keymap"],
            Self::Tips => &["getting started", "show tips", "hints"],
            Self::SavingOnWindows => &["microsoft defender", "saving"],
            Self::Theme => &["theme", "dark", "light", "themes folder"],
            Self::Colours => &[
                "accent",
                "3d view",
                "background",
                "grid",
                "contrast",
                "high contrast",
                "accessibility",
                "forced colours",
                "body colour",
                "default colour",
                "bodies",
            ],
            Self::Interface => &[
                "size",
                "scale",
                "title bar",
                "hover help",
                "tooltips",
                "delay",
                "messages",
                "notes",
                "accessibility",
                "screen reader",
                "text size",
                "zoom",
            ],
            Self::InTheView => &[
                "edges",
                "edge width",
                "outlines",
                "silhouettes",
                "view cube",
                "corner",
                "size",
                "principal planes",
                "axes",
                "origin",
            ],
            Self::RenderedView => &[
                "rendered",
                "render",
                "lighting",
                "sun",
                "light direction",
                "shadows",
                "bounced light",
                "indirect",
                "sky",
                "sky picture",
                "backdrop",
                "background",
                "floor",
                "ground",
                "hdr",
                "environment",
                "exposure",
                "colour temperature",
            ],
            Self::NavigationView => &[
                "projection",
                "perspective",
                "orthographic",
                "field of view",
                "view changes",
                "animation",
                "motion",
                "reduced motion",
                "accessibility",
            ],
            Self::Input => &[
                "input mode",
                "mouse",
                "touchpad",
                "laptop",
                "fusion",
                "freecad",
                "blender",
                "solidworks",
            ],
            Self::Movement => &[
                "orbit speed",
                "zoom speed",
                "scrolling",
                "zoom toward",
                "orbit around",
                "invert",
                "rotate",
            ],
            Self::SketchEditing => &["look at the sketch", "escape", "finish"],
            Self::SketchInference => &[
                "infer",
                "inference",
                "snapping",
                "horizontal",
                "vertical",
                "parallel",
                "perpendicular",
                "tangent",
                "equal length",
                "coincident",
                "midpoint",
                "intersection",
                "quadrant",
                "tracks",
            ],
            Self::SketchStart => &[
                "constraint glyphs",
                "snapping",
                "snap to the grid",
                "round sizes",
                "typed values",
                "dimensions",
                "auto-hide",
                "crowded",
            ],
            Self::GraphicsDisplay => &["vsync", "frame rate"],
            Self::GraphicsQuality => &[
                "anti-aliasing",
                "multisampling",
                "shading",
                "curve smoothness",
            ],
            Self::GraphicsAdapter => &["prefer", "adapter", "power", "performance", "details"],
        }
    }

    pub fn matches(self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        let title = self.title().to_lowercase();
        query
            .split_whitespace()
            .all(|term| title.contains(term) || self.words().iter().any(|word| word.contains(term)))
    }

    pub fn of_tab(tab: PreferencesTab) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|section| section.tab() == tab)
            .collect()
    }

    pub fn restored_with(tab: PreferencesTab) -> Vec<Self> {
        Self::of_tab(tab)
            .into_iter()
            .filter(|section| section.is_resettable())
            .collect()
    }

    pub fn is_resettable(self) -> bool {
        !matches!(
            self,
            Self::Cloud | Self::Keyboard | Self::Tips | Self::SavingOnWindows
        )
    }

    pub fn restored_words(self) -> Option<String> {
        let graphics = Graphics::default();
        let on_off = |on: bool| if on { "on" } else { "off" };

        let words = match self {
            Self::Units => "millimetres and degrees".to_owned(),
            Self::Numbers => "automatic decimal places with trailing zeros shown".to_owned(),
            Self::Files => "starting with an empty model, ten recent files listed, the start \
                            card shown on empty models and Home shown when caditor starts"
                .to_owned(),
            Self::NewModels => "new models starting empty".to_owned(),

            Self::FeatureTree => {
                "double-click editing a feature and one body made of separate pieces".to_owned()
            }

            Self::VersionHistory => "the standard version history".to_owned(),
            Self::Exports => "export choices remembered between sessions and the slicer program \
                              found automatically"
                .to_owned(),
            Self::Assistant => "the AI assistant's provider, models, custom API address, CLI \
                                programs and allowed folders (saved API keys stay)"
                .to_owned(),
            Self::Theme => "the system theme".to_owned(),
            Self::Colours => "the theme's own accent, 3D view, grid and body colours and contrast \
                              following the system"
                .to_owned(),
            Self::Interface => "normal interface size, caditor's title bar, standard hover help \
                                and refusal notes that fade"
                .to_owned(),
            Self::InTheView => "standard edges with outlines, the view cube shown at its standard \
                                size at the top right and principal planes shown only when needed"
                .to_owned(),

            Self::RenderedView => {
                "the rendered view's first lighting and no sky picture".to_owned()
            }

            Self::NavigationView => {
                "perspective with the standard field of view and view changes".to_owned()
            }

            Self::Input => "the caditor input mode".to_owned(),
            Self::Movement => "normal orbit and zoom speeds, zooming and orbiting about the \
                               pointer, scrolling up to zoom in and orbiting not inverted"
                .to_owned(),

            Self::SketchEditing => {
                "looking at a sketch when it opens and Escape finishing it".to_owned()
            }

            Self::SketchInference => "every kind of constraint inferred while drawing".to_owned(),
            Self::SketchStart => "constraint glyphs, snapping, size rounding, typed dimensions \
                                  and auto-hiding crowded marks on, and grid snapping and model \
                                  dimensions off"
                .to_owned(),
            Self::GraphicsDisplay => format!(
                "vsync {} and the frame rate set to {}",
                on_off(graphics.vsync),
                graphics.frame_limit.label()
            ),
            Self::GraphicsQuality => format!(
                "{} anti-aliasing, {} shading and {} curves",
                graphics::msaa_label(graphics.msaa),
                graphics::shading_label(graphics.shading),
                graphics.curves.label()
            ),
            Self::GraphicsAdapter => format!(
                "the graphics adapter preference set to {}",
                graphics::adapter_label(graphics.adapter)
            ),
            Self::Cloud | Self::Keyboard | Self::Tips | Self::SavingOnWindows => return None,
        };

        Some(words)
    }

    pub fn is_default(self, preferences: &Preferences) -> bool {
        let mut reset = preferences.clone();

        self.copy(&mut reset, &Preferences::default());
        reset == *preferences
    }

    pub fn copy(self, to: &mut Preferences, from: &Preferences) {
        match self {
            Self::Units => {
                to.unit = from.unit;
                to.angle = from.angle;
            }

            Self::Numbers => to.numbers = from.numbers,

            Self::Files => {
                to.startup = from.startup;
                to.recent_listed = from.recent_listed;
                to.onboarding.start_card = from.onboarding.start_card;
                to.onboarding.home = from.onboarding.home;
            }

            Self::NewModels => to.default_template.clone_from(&from.default_template),

            Self::FeatureTree => {
                to.double_click = from.double_click;
                to.new_bodies = from.new_bodies;
            }

            Self::VersionHistory => to.retention = from.retention,

            Self::Exports => {
                to.slicer_program.clone_from(&from.slicer_program);
                to.export_memory = from.export_memory;

                if to.export_memory == ExportMemory::SessionOnly {
                    to.exports.clone_from(&from.exports);
                }
            }

            Self::Cloud | Self::Keyboard | Self::Tips | Self::SavingOnWindows => {}
            Self::Assistant => to.assistant.clone_from(&from.assistant),
            Self::Theme => to.appearance.theme = from.appearance.theme.clone(),

            Self::Colours => {
                to.appearance.accent = from.appearance.accent;
                to.appearance.view = from.appearance.view;
                to.appearance.grid = from.appearance.grid;
                to.appearance.body = from.appearance.body;
                to.appearance.high_contrast = from.appearance.high_contrast;
                to.appearance.follows_system_contrast = from.appearance.follows_system_contrast;
            }

            Self::Interface => {
                to.appearance.scale = from.appearance.scale;
                to.title_bar = from.title_bar;
                to.tooltip_delay = from.tooltip_delay;
                to.notice_time = from.notice_time;
            }

            Self::InTheView => to.view_details = from.view_details,

            Self::RenderedView => {
                to.lighting = from.lighting;
                to.backdrop.clone_from(&from.backdrop);
            }

            Self::NavigationView => {
                to.navigation.projection = from.navigation.projection;
                to.navigation.field_of_view = from.navigation.field_of_view;
                to.navigation.transitions = from.navigation.transitions;
            }

            Self::Input => to.navigation.input_mode = from.navigation.input_mode,

            Self::Movement => {
                to.navigation.orbit_speed = from.navigation.orbit_speed;
                to.navigation.zoom_speed = from.navigation.zoom_speed;
                to.navigation.invert_zoom = from.navigation.invert_zoom;
                to.navigation.zoom_toward = from.navigation.zoom_toward;
                to.navigation.orbit_around = from.navigation.orbit_around;
                to.navigation.invert_orbit_x = from.navigation.invert_orbit_x;
                to.navigation.invert_orbit_y = from.navigation.invert_orbit_y;
            }

            Self::SketchEditing => {
                to.sketching.look_at_on_entering = from.sketching.look_at_on_entering;
                to.sketching.escape_finishes = from.sketching.escape_finishes;
            }

            Self::SketchInference => to.sketching.inferred = from.sketching.inferred,
            Self::SketchStart => to.sketching.at_start = from.sketching.at_start,

            Self::GraphicsDisplay => {
                to.graphics.vsync = from.graphics.vsync;
                to.graphics.frame_limit = from.graphics.frame_limit;
            }

            Self::GraphicsQuality => {
                to.graphics.msaa = from.graphics.msaa;
                to.graphics.shading = from.graphics.shading;
                to.graphics.curves = from.graphics.curves;
            }

            Self::GraphicsAdapter => to.graphics.adapter = from.graphics.adapter,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        preferences::{FieldOfView, PreferenceChange, TooltipDelay},
        units::LengthUnit,
    };

    #[test]
    fn every_tab_restores_exactly_its_resettable_sections() {
        for section in Section::ALL {
            assert!(
                PreferencesTab::ALL.contains(&section.tab()),
                "{section:?} sits on no tab"
            );
            assert!(!section.title().is_empty() && !section.words().is_empty());
        }

        let ids: Vec<&str> = Section::ALL.iter().map(|section| section.id()).collect();

        for (index, id) in ids.iter().enumerate() {
            assert!(!ids[index + 1..].contains(id), "{id} is used twice");
        }

        let mut changed = Preferences::default();

        changed.apply(PreferenceChange::Unit(LengthUnit::Metre));
        changed.apply(PreferenceChange::TooltipDelay(TooltipDelay::Later));
        changed.apply(PreferenceChange::FieldOfView(FieldOfView::Wide));

        assert!(!Section::Units.is_default(&changed));
        assert!(Section::NewModels.is_default(&changed));
        assert!(!Section::Interface.is_default(&changed));

        changed.apply(PreferenceChange::SectionDefaults(Section::Interface));

        assert_eq!(changed.tooltip_delay, TooltipDelay::Standard);
        assert_eq!(changed.unit, LengthUnit::Metre);
        assert_eq!(changed.navigation.field_of_view, FieldOfView::Wide);

        changed.apply(PreferenceChange::Defaults(PreferencesTab::Navigation));

        assert_eq!(changed.navigation.field_of_view, FieldOfView::Standard);
        assert_eq!(changed.unit, LengthUnit::Metre);
    }

    #[test]
    fn every_tab_names_each_section_it_restores_and_the_graphics_words_come_from_the_defaults() {
        for tab in PreferencesTab::ALL {
            let words = tab.defaults();

            for section in Section::of_tab(tab) {
                assert_eq!(
                    section.restored_words().is_some(),
                    section.is_resettable(),
                    "{section:?}"
                );

                if let Some(named) = section.restored_words() {
                    assert!(words.contains(&named), "{tab:?} does not name {section:?}");
                }
            }
        }

        let graphics = PreferencesTab::Graphics.defaults();

        for label in ["vsync on", "No limit", "4×", "Enhanced", "Smooth", "Auto"] {
            assert!(
                graphics.contains(label),
                "{label} is missing from {graphics}"
            );
        }

        assert!(!graphics.contains("standard shading"));
        assert!(!graphics.contains("display's frame rate"));

        let general = PreferencesTab::General.defaults();

        for named in ["AI assistant", "slicer program", "start card", "Home"] {
            assert!(general.contains(named), "{named} is missing from {general}");
        }

        assert!(
            PreferencesTab::Sketching
                .defaults()
                .contains("size rounding")
        );
        assert!(
            PreferencesTab::Sketching
                .defaults()
                .contains("constraint inferred")
        );
        assert!(PreferencesTab::Navigation.defaults().contains("input mode"));
        assert!(
            PreferencesTab::Navigation
                .defaults()
                .contains("not inverted")
        );
        assert!(PreferencesTab::Appearance.defaults().contains("grid"));
        assert!(
            PreferencesTab::Appearance
                .defaults()
                .contains("refusal notes")
        );
        assert!(
            PreferencesTab::Appearance
                .defaults()
                .contains("contrast following the system")
        );
    }

    #[test]
    fn a_search_finds_sections_by_their_title_or_their_settings_names() {
        let found = |query: &str| -> Vec<Section> {
            Section::ALL
                .into_iter()
                .filter(|section| section.matches(query))
                .collect()
        };

        assert_eq!(found("field of view"), [Section::NavigationView]);
        assert_eq!(found("ZOOM toward"), [Section::Movement]);
        assert_eq!(found("view cube"), [Section::InTheView]);
        assert!(found("grid").contains(&Section::Colours));
        assert!(found("grid").contains(&Section::SketchStart));
        assert!(found("no such setting").is_empty());
        assert_eq!(found("").len(), Section::ALL.len());
    }
}
