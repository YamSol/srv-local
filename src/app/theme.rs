//! Direção visual "Rack de usina": painel quase preto, fósforo âmbar,
//! IBM Plex Mono, LEDs de status, linhas de 1 px e nenhum canto arredondado.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Visuals,
};

/// Fundo da janela.
pub const BG: Color32 = Color32::from_rgb(0x0E, 0x0D, 0x0B);
/// Faixas e painéis.
pub const PANEL: Color32 = Color32::from_rgb(0x16, 0x14, 0x11);
/// Linha selecionada / hover.
pub const RAISED: Color32 = Color32::from_rgb(0x1F, 0x1B, 0x15);
/// Linhas de 1 px.
pub const LINE: Color32 = Color32::from_rgb(0x2E, 0x29, 0x21);
/// Âmbar aceso: tudo certo, foco, ação.
pub const AMBER: Color32 = Color32::from_rgb(0xFF, 0xB0, 0x00);
/// Âmbar apagado: subindo, trabalho em andamento.
pub const AMBER_DIM: Color32 = Color32::from_rgb(0x7A, 0x56, 0x00);
/// Alarme.
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x4A, 0x1C);
/// Texto principal: papel quente.
pub const TEXT: Color32 = Color32::from_rgb(0xE8, 0xDC, 0xC0);
/// Texto secundário.
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x8A, 0x7F, 0x6A);

pub fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// Família do peso semibold, para títulos e rótulos.
pub fn bold() -> FontFamily {
    FontFamily::Name("plex-semibold".into())
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, bold())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "plex".into(),
        FontData::from_static(include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf")).into(),
    );
    fonts.font_data.insert(
        "plex-semibold".into(),
        FontData::from_static(include_bytes!(
            "../../assets/fonts/IBMPlexMono-SemiBold.ttf"
        ))
        .into(),
    );
    // Plex primeiro em tudo; as fontes padrão do egui ficam de reserva para símbolos.
    for family in [FontFamily::Monospace, FontFamily::Proportional] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "plex".into());
    }
    let mut semibold = vec!["plex-semibold".to_owned()];
    semibold.extend(
        fonts.families[&FontFamily::Monospace]
            .iter()
            .skip(1)
            .cloned(),
    );
    fonts.families.insert(bold(), semibold);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, strong(15.0)),
            (TextStyle::Body, mono(13.0)),
            (TextStyle::Monospace, mono(12.5)),
            (TextStyle::Button, strong(12.0)),
            (TextStyle::Small, mono(10.5)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.window_margin = Margin::same(14);
        style.visuals = visuals();
    });
}

fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    let square = CornerRadius::ZERO;
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL;
    v.window_stroke = Stroke::new(1.0, AMBER_DIM);
    v.window_corner_radius = square;
    v.menu_corner_radius = square;
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = AMBER;
    v.error_fg_color = RED;
    v.warn_fg_color = AMBER;
    v.selection.bg_fill = AMBER_DIM;
    v.selection.stroke = Stroke::new(1.0, AMBER);
    v.text_cursor.stroke = Stroke::new(2.0, AMBER);

    let w = &mut v.widgets;
    for (state, fill, stroke, fg) in [
        (&mut w.noninteractive, BG, LINE, TEXT_DIM),
        (&mut w.inactive, PANEL, LINE, TEXT),
        (&mut w.hovered, RAISED, AMBER_DIM, AMBER),
        (&mut w.active, AMBER, AMBER, BG),
        (&mut w.open, RAISED, AMBER, AMBER),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.fg_stroke = Stroke::new(1.0, fg);
        state.corner_radius = square;
        state.expansion = 0.0;
    }
    v
}
