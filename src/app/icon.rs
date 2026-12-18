//! Ícone desenhado em código: uma plaqueta de instrumento com um LED.
//!
//! A cor do LED diz o estado geral, então o ícone da bandeja muda sozinho:
//! verde quando tudo que está ligado está no ar, vermelho quando algo falhou,
//! ocre trabalhando e apagado quando o Docker não responde.

use super::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Led {
    /// Tudo o que está ligado está no ar.
    Ok,
    /// Alguma instância ligada parada ou com problema.
    Alert,
    /// Trabalhando (boot, pull…).
    Busy,
    /// Docker sem resposta.
    Off,
}

/// RGBA `size`×`size`.
pub fn render(led: Led, size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    let body = theme::rgb(theme::PANEL);
    let edge = theme::rgb(theme::INK);
    let slot = theme::rgb(theme::LINE);
    let led_rgb = match led {
        Led::Ok => theme::rgb(theme::OK),
        Led::Alert => theme::rgb(theme::DANGER),
        Led::Busy => theme::rgb(theme::WARN),
        Led::Off => theme::rgb(theme::LINE_DARK),
    };

    // Corpo: uma plaqueta retangular com borda de tinta de 1/16.
    let (top, bottom) = (s * 0.22, s * 0.78);
    let border = (s / 16.0).max(1.0);
    // LED: círculo à direita; ranhuras de ventilação à esquerda.
    let (cx, cy, r) = (s * 0.70, s * 0.5, s * 0.13);

    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let i = ((y * size + x) * 4) as usize;
            let inside = fy >= top && fy < bottom;
            if !inside {
                continue;
            }
            let on_border =
                fy < top + border || fy >= bottom - border || fx < border || fx >= s - border;
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let slot_band =
                fx > s * 0.16 && fx < s * 0.46 && ((fy - top) / (s / 8.0)) as i32 % 2 == 1;
            let color = if on_border {
                edge
            } else if d <= r {
                led_rgb
            } else if slot_band {
                slot
            } else {
                body
            };
            px[i..i + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tamanho_e_transparencia() {
        let px = render(Led::Ok, 32);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0, "canto transparente");
        let center = ((16 * 32 + 22) * 4) as usize;
        assert_eq!(&px[center..center + 3], &theme::rgb(theme::OK));
    }

    #[test]
    fn led_muda_com_o_estado() {
        assert_ne!(render(Led::Ok, 32), render(Led::Alert, 32));
    }
}
