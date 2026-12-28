//! Colors (0xAARRGGBB) and sizes (in 96-DPI pixels) for the whole interface.

/// Blue, the main color. Used sparingly.
pub const ACCENT: u32 = 0xFF4666FF;
/// The selection frame.
pub const FRAME: u32 = 0xFF4666FF;
/// Accent for text on the dark tooltip.
pub const ACCENT_PALE: u32 = 0xFFB4C1FF;
pub const PEACH: u32 = 0xFFFFC9B5;
pub const CREAM: u32 = 0xF5FBFCFF;
pub const WHITE: u32 = 0xFFFFFFFF;
pub const INK: u32 = 0xFF2F3550;
pub const INK_SOFT: u32 = 0xFF7C839B;
pub const SHADOW: u32 = 0x33000000;

pub const FONT: &str = "Segoe UI Semibold";
pub const FONT_SIZE: f32 = 13.0;
pub const PILL_HEIGHT: f32 = 28.0;
pub const PILL_PADDING: f32 = 12.0;
pub const BORDER: f32 = 1.5;
pub const HANDLE_RADIUS: f32 = 4.0;
/// Larger than the visible handle, so it stays easy to grab.
pub const GRAB_RADIUS: f32 = 9.0;

pub const PANEL_RADIUS: f32 = 5.0;
pub const BUTTON_RADIUS: f32 = 6.0;
pub const LABEL_RADIUS: f32 = 6.0;
pub const TOOLTIP_RADIUS: f32 = 4.5;
/// 0 gives circular corners; 1 stretches them along the edges like a squircle.
pub const SMOOTHING: f32 = 0.2;
pub const ICON_STROKE: f32 = 1.5;

pub const PANEL: u32 = 0xFFFBFCFF;
pub const TOOLTIP: u32 = 0xF0252836;
/// Hover and active backgrounds. Blue is the only accent in the toolbars.
pub const HOVER: u32 = 0x224666FF;
pub const ACTIVE: u32 = 0xFFD0D9FF;
pub const INK_FAINT: u32 = 0xFFC8CDDB;
pub const DIVIDER: u32 = 0xFFE3E7F3;

/// Drawing colors: softened, but strong enough to stand out on a screenshot.
pub const PALETTE: [u32; 9] = [
    0xFFF25C66, // coral
    0xFFFF9F5A, // apricot
    0xFFFFD84D, // yellow
    0xFF4CC790, // mint
    0xFF4FA8F0, // sky
    0xFF9B82F3, // lavender
    0xFFF582B5, // pink
    0xFF25222E, // ink
    0xFFFFFFFF, // white
];
/// The cell after the last color opens the color dialog.
pub const CUSTOM_SWATCH: usize = PALETTE.len();
/// 125 of 255: the text under the marker stays readable.
pub const MARKER_ALPHA: u32 = 0x7D00_0000;
pub const DRAW_FONT: &str = "Segoe UI";

/// Colors of the settings window.
pub struct Colors {
    pub background: u32,
    pub ink: u32,
    pub soft: u32,
    pub line: u32,
    pub outline: u32,
    pub field: u32,
    pub hover: u32,
    pub off: u32,
    pub accent: u32,
    /// The selected option of a choice.
    pub chosen: u32,
    pub chosen_ink: u32,
}

pub const LIGHT: Colors = Colors {
    background: 0xFFFBFCFF,
    ink: 0xFF2F3550,
    soft: 0xFF656C85,
    line: 0xFFE6E9F4,
    outline: 0xFFD5DAEB,
    field: 0xFFFFFFFF,
    hover: 0xFFEEF1FF,
    off: 0xFFC6CBDB,
    accent: ACCENT,
    chosen: ACCENT,
    chosen_ink: WHITE,
};

pub const DARK: Colors = Colors {
    background: 0xFF1D1F28,
    ink: 0xFFEAECF5,
    soft: 0xFFA0A5B8,
    line: 0xFF30333F,
    outline: 0xFF424656,
    field: 0xFF272A35,
    hover: 0xFF343A52,
    off: 0xFF555A6C,
    accent: 0xFF4666FF,
    chosen: 0xFF4666FF,
    chosen_ink: WHITE,
};

/// The made-up screen in the blur preview.
pub const SAMPLE: u32 = 0xFF2F3342;
pub const SAMPLE_INK: u32 = 0xFFEAECF5;

/// Block size of the blur tools, in 96-DPI pixels. Larger hides more.
pub const CONCEAL_BLOCK: f32 = 14.0;
