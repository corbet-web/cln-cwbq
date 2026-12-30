//! Ground, ink, accent, polarity, contrast and typefaces, as the screen shows them.

use std::collections::BTreeSet;

use super::{DESK, Found, Looked, Measured, dark, number, on_screens, on_view, texts, unreadable};
use crate::design::DesignCheck;
use crate::gather::view;

pub type Rgb = [u8; 3];

pub fn rgb(hex: &str) -> Option<Rgb> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let at = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some([at(0)?, at(2)?, at(4)?])
}

fn linear(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2 relative luminance.
pub fn luminance(c: Rgb) -> f64 {
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}

pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn lab(c: Rgb) -> [f64; 3] {
    let [r, g, b] = c.map(linear);
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.950_47;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.088_83;
    let f = |t: f64| {
        if t > 0.008_856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    [
        116.0 * f(y) - 16.0,
        500.0 * (f(x) - f(y)),
        200.0 * (f(y) - f(z)),
    ]
}

/// The distance of two colours in CIELAB (Delta E 1976).
pub fn delta_e(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (lab(a), lab(b));
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

const TOLERANCE: f64 = 2.0;

/// `ground`, `ink` and `accent` of `look` and `brand`.
pub fn srgb(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let field = check.field.as_str();
    if !matches!(field, "ground" | "ink" | "accent") {
        return Measured::unmeasured(format!("nobody measures colour.srgb for {field} yet"));
    }
    let scheme = dark(looked.design);
    let found = on_view(looked, view(DESK, scheme), |_, _, probe| {
        let Some(wanted) = probe.wanted.get(&check.id).and_then(|w| w.as_deref()) else {
            return Found::unread("the wanted value is not a colour the browser knows");
        };
        let Some(want) = rgb(wanted) else {
            return Found::unread("the wanted colour could not be read");
        };
        let near = |hex: &str| rgb(hex).is_some_and(|c| delta_e(c, want) <= TOLERANCE);
        match field {
            "ground" => Found::judge(
                near(&probe.ground),
                probe.ground.clone(),
                format!("the page's ground is not {wanted}"),
            ),
            "ink" => match &probe.ink {
                Some(ink) => Found::judge(
                    near(ink),
                    ink.clone(),
                    format!("the running text is not in {wanted}"),
                ),
                None if probe.chars == 0 => Found::nothing("text"),
                None => Found::unread("there is text whose ink cannot be read"),
            },
            _ => match probe.colours.iter().find(|c| near(c)) {
                Some(c) => Found::kept(c.clone()),
                None => Found::broken(
                    probe
                        .colours
                        .iter()
                        .take(8)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" "),
                    format!("nothing on the page is in the accent {wanted}"),
                ),
            },
        }
    });
    Measured {
        found,
        note: Some(format!(
            "Delta E (CIELAB 1976) at most {TOLERANCE}, read in the {} scheme",
            if scheme { "dark" } else { "light" }
        )),
    }
}

/// Middle grey: a ground above it is light, below it dark.
const MIDDLE: f64 = 0.18;

pub fn polarity(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let wanted = check.value.as_ref().and_then(|v| v.as_str()).unwrap_or("");
    if !matches!(wanted, "light" | "dark") {
        return Measured::unmeasured(format!(
            "nobody measures the polarity {wanted:?} on a web page"
        ));
    }
    on_view(looked, view(DESK, dark(looked.design)), |_, _, probe| {
        let Some(ground) = rgb(&probe.ground) else {
            return Found::open("the ground was not read");
        };
        let ink = probe.ink.as_deref().and_then(rgb);
        if ink.is_none() && probe.chars > 0 {
            return Found::unread("there is text whose ink cannot be read");
        }
        let (g, i) = (luminance(ground), ink.map(luminance));
        let good = if wanted == "light" {
            g > MIDDLE && i.is_none_or(|i| g > i)
        } else {
            g < MIDDLE && i.is_none_or(|i| g < i)
        };
        let ink = i.map_or("no text".to_owned(), |i| format!("ink luminance {i:.2}"));
        Found::judge(
            good,
            format!("ground {} (luminance {g:.2}), {ink}", probe.ground),
            format!("the page is not {wanted}"),
        )
    })
    .into()
}

/// `contrast-min` over every text on its background, in both schemes.
pub fn contrast(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let Some(min) = number(check.value.as_ref()) else {
        return unreadable(check);
    };
    on_screens(
        looked,
        |v| v.width == DESK,
        |_, shot, probe| {
            let worst = probe
                .pairs
                .iter()
                .filter_map(|p| Some((contrast_ratio(rgb(&p.fg)?, rgb(&p.bg)?), p)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let scheme = if shot.view.dark { "dark" } else { "light" };
            match worst {
                Some((ratio, p)) if ratio + 0.005 < min => {
                    let mut f = Found::broken(
                        format!("{ratio:.2} in {scheme}: {} on {}", p.fg, p.bg),
                        format!("a text has less than {min}:1 contrast"),
                    );
                    f.place = Some(p.el.clone());
                    f
                }
                _ if probe.skipped_pairs > 0 => on_pictures(probe.skipped_pairs),
                Some((ratio, _)) => Found::kept(format!("at least {ratio:.2}")),
                None => no_pairs(probe.chars),
            }
        },
    )
    .into()
}

fn on_pictures(texts: u64) -> Found {
    Found::unread(format!(
        "{texts} texts lie on pictures or gradients, where contrast is not measured"
    ))
}

/// Not one text with a colour behind it: either there is no text, or it was not read.
fn no_pairs(chars: u64) -> Found {
    if chars == 0 {
        Found::nothing("text")
    } else {
        Found::unread("there is text whose colours cannot be read")
    }
}

/// The contrast asked of a half-transparent fill when the design asks for less: cdsq's bound,
/// which leaves room for 8-bit rounding.
const WASH_MIN: f64 = 4.6;

/// The whole-work check: every text on what really lies behind it, half-transparent fills laid
/// over each other, and nothing that is to be read dimmed by `opacity`.
pub fn contrast_composited(_: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let min = ["look", "brand"]
        .iter()
        .find_map(|c| number(looked.design.value_of(c, "contrast-min")))
        .unwrap_or(4.5);
    let found = on_screens(
        looked,
        |v| v.width == DESK,
        |_, shot, probe| {
            let scheme = if shot.view.dark { "dark" } else { "light" };
            let short = probe.pairs.iter().find_map(|p| {
                let ratio = contrast_ratio(rgb(&p.fg)?, rgb(&p.bg)?);
                let need = if p.washed { min.max(WASH_MIN) } else { min };
                (ratio + 0.005 < need).then_some((ratio, need, p))
            });
            if let Some((ratio, need, p)) = short {
                let mut f = Found::broken(
                    format!("{ratio:.2} in {scheme}: {} on {}", p.fg, p.bg),
                    format!("a text has less than {need}:1 contrast with what lies behind it"),
                );
                f.place = Some(p.el.clone());
                return f;
            }
            if let Some(el) = probe.dimmed.first() {
                let mut f = Found::broken(
                    format!("{} element(s) below opacity 1", probe.dimmed.len()),
                    "opacity dims text or a disabled control",
                );
                f.place = Some(el.clone());
                f
            } else if probe.skipped_pairs > 0 {
                on_pictures(probe.skipped_pairs)
            } else if probe.pairs.is_empty() {
                no_pairs(probe.chars)
            } else {
                Found::kept("every text holds it")
            }
        },
    );
    Measured {
        found,
        note: Some(format!(
            "{min}:1, {}:1 on half-transparent fills; hover and selection are not set off",
            min.max(WASH_MIN)
        )),
    }
}

/// `type-base`: the size most of the running text is set in.
pub fn font_size(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    if check.field != "type-base" {
        return Measured::unmeasured(format!(
            "nobody measures type.font_size for {} yet",
            check.field
        ));
    }
    let Some(wanted) = number(check.value.as_ref()) else {
        return unreadable(check);
    };
    on_view(looked, view(DESK, dark(looked.design)), |_, _, probe| {
        Found::judge(
            (probe.text_size - wanted).abs() <= 0.5,
            probe.text_size,
            format!("the body text is not {wanted}px"),
        )
    })
    .into()
}

/// `display-face`, `body-face`, `mono-face`: the first family of the stack that is asked for.
pub fn font_family(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let slot = match check.field.as_str() {
        "display-face" => "display",
        "body-face" => "body",
        "mono-face" => "mono",
        other => {
            return Measured::unmeasured(format!("nobody measures the typeface of {other} yet"));
        }
    };
    let wanted = texts(check.value.as_ref());
    let Some(first) = wanted.first() else {
        return unreadable(check);
    };
    let at = view(DESK, dark(looked.design));
    on_view(looked, at, |_, _, probe| match probe.faces.get(slot) {
        Some(used) if !used.is_empty() => {
            let wrong: BTreeSet<String> = used
                .iter()
                .filter(|(family, _)| !family.eq_ignore_ascii_case(first))
                .map(|(family, el)| format!("{family} ({el})"))
                .collect();
            Found::judge(
                wrong.is_empty(),
                if wrong.is_empty() {
                    first.clone()
                } else {
                    wrong.into_iter().collect::<Vec<_>>().join(", ")
                },
                format!("{slot} text does not ask for {first} first"),
            )
        }
        // Running text outside paragraphs and lists is there, its typeface is not read.
        _ if slot == "body" && probe.prose_chars > 0 => {
            Found::unread("the running text stands outside paragraphs and lists")
        }
        _ => Found::nothing(match slot {
            "display" => "heading",
            "body" => "running text",
            _ => "code",
        }),
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_and_distance_are_the_known_ones() {
        let (black, white) = ([0, 0, 0], [255, 255, 255]);
        assert!((contrast_ratio(black, white) - 21.0).abs() < 0.01);
        assert!(delta_e(white, white) < 0.001);
        assert!(delta_e([0x33, 0x66, 0x99], [0x33, 0x66, 0x9a]) < 2.0);
        assert!(delta_e([0x33, 0x66, 0x99], [0x44, 0x66, 0x99]) > 2.0);
        assert_eq!(rgb("#0a10ff"), Some([10, 16, 255]));
        assert_eq!(rgb("red"), None);
    }
}
