//! Direção visual "Bancada": instrumento de oficina em luz de dia.
//!
//! Papel osso, tinta quente, um acento de óxido e cores de estado com
//! significado próprio (verde no ar, ocre subindo, vermelho problema). Barlow
//! Semi Condensed nos títulos, Barlow no texto e IBM Plex Mono só nos dados.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Visuals,
};

/// Fundo da janela: papel osso.
pub const BG: Color32 = Color32::from_rgb(0xED, 0xE6, 0xD8);
/// Faixas, campos e painéis.
pub const PANEL: Color32 = Color32::from_rgb(0xF4, 0xEF, 0xE4);
/// Campo de texto, um tom acima do painel.
pub const FIELD: Color32 = Color32::from_rgb(0xF8, 0xF4, 0xEC);
/// Linha selecionada / hover.
pub const RAISED: Color32 = Color32::from_rgb(0xE2, 0xD8, 0xC5);
/// Linhas de 1 px.
pub const LINE: Color32 = Color32::from_rgb(0xC9, 0xBE, 0xA9);
/// Linha mais firme (divisórias principais).
pub const LINE_DARK: Color32 = Color32::from_rgb(0xA9, 0x9D, 0x87);
/// Texto principal e estrutura.
pub const INK: Color32 = Color32::from_rgb(0x1A, 0x17, 0x14);
/// Texto secundário.
pub const INK_DIM: Color32 = Color32::from_rgb(0x6E, 0x65, 0x57);
/// Acento: ação principal, seleção, links, aviso.
pub const ACCENT: Color32 = Color32::from_rgb(0xC8, 0x46, 0x1D);
/// Acento pressionado / hover.
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x9F, 0x34, 0x13);
/// Texto sobre cor cheia.
pub const PAPER: Color32 = Color32::from_rgb(0xF4, 0xEF, 0xE4);
/// No ar.
pub const OK: Color32 = Color32::from_rgb(0x2F, 0x6B, 0x45);
/// Subindo / atenção.
pub const WARN: Color32 = Color32::from_rgb(0xA8, 0x6A, 0x12);
/// Problema / perigo / alarme.
pub const DANGER: Color32 = Color32::from_rgb(0xA1, 0x26, 0x1B);

pub fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// Família do peso semibold, para rótulos e botões.
pub fn bold() -> FontFamily {
    FontFamily::Name("barlow-semibold".into())
}

/// Família condensada dos títulos.
pub fn display() -> FontFamily {
    FontFamily::Name("barlow-display".into())
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, bold())
}

pub fn title(size: f32) -> FontId {
    FontId::new(size, display())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
    };
    add(
        "plex",
        include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf"),
    );
    add(
        "plex-semibold",
        include_bytes!("../../assets/fonts/IBMPlexMono-SemiBold.ttf"),
    );
    add(
        "barlow",
        include_bytes!("../../assets/fonts/Barlow-Regular.ttf"),
    );
    add(
        "barlow-medium",
        include_bytes!("../../assets/fonts/Barlow-Medium.ttf"),
    );
    add(
        "barlow-semibold",
        include_bytes!("../../assets/fonts/Barlow-SemiBold.ttf"),
    );
    add(
        "barlow-display",
        include_bytes!("../../assets/fonts/BarlowSemiCondensed-SemiBold.ttf"),
    );

    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "plex".into());
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "barlow".into());
    // Símbolos ( ► ■ ↓ … ) que o Barlow não tiver caem no Plex Mono e depois
    // nas fontes padrão do egui.
    let plex_chain = fonts.families[&FontFamily::Monospace].clone();
    let mut semibold = vec![
        "barlow-semibold".to_owned(),
        "barlow-medium".to_owned(),
        "barlow".to_owned(),
    ];
    semibold.extend(plex_chain.iter().skip(1).cloned());
    fonts
        .families
        .insert(FontFamily::Name("barlow-semibold".into()), semibold);
    let mut display = vec![
        "barlow-display".to_owned(),
        "barlow-semibold".to_owned(),
        "barlow".to_owned(),
    ];
    display.extend(plex_chain.iter().skip(1).cloned());
    fonts
        .families
        .insert(FontFamily::Name("barlow-display".into()), display);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, title(20.0)),
            (TextStyle::Body, sans(14.5)),
            (TextStyle::Monospace, mono(12.5)),
            (TextStyle::Button, strong(13.5)),
            (TextStyle::Small, sans(12.0)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.window_margin = Margin::same(16);
        style.visuals = visuals();
    });
}

fn visuals() -> Visuals {
    let mut v = Visuals::light();
    let radius = CornerRadius::same(2);
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = PANEL;
    v.window_stroke = Stroke::new(1.0, INK);
    v.window_corner_radius = CornerRadius::same(3);
    v.menu_corner_radius = CornerRadius::same(3);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.override_text_color = Some(INK);
    v.hyperlink_color = ACCENT;
    v.error_fg_color = DANGER;
    v.warn_fg_color = WARN;
    v.selection.bg_fill = Color32::from_rgb(0xE9, 0xC9, 0xB8);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);

    let w = &mut v.widgets;
    for (state, fill, stroke, fg) in [
        (&mut w.noninteractive, BG, LINE, INK_DIM),
        (&mut w.inactive, PANEL, LINE, INK),
        (&mut w.hovered, RAISED, ACCENT, INK),
        (&mut w.active, ACCENT, ACCENT_DARK, PAPER),
        (&mut w.open, RAISED, ACCENT, INK),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.fg_stroke = Stroke::new(1.0, fg);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    v
}
