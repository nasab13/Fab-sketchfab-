use std::path::Path;

/// Mapping table for Arabic/Persian letters to Unicode Presentation Forms-A/B:
/// `(base_char, isolated, final_form, initial_form, medial_form, joins_to_next)`.
/// Right-joining-only letters (`ا د ذ ر ز ژ و آ أ إ ؤ ة`) have `joins_to_next = false`.
const SHAPING_TABLE: &[(char, char, char, char, char, bool)] = &[
    ('\u{0621}', '\u{FE80}', '\u{FE80}', '\u{FE80}', '\u{FE80}', false), // ء
    ('\u{0622}', '\u{FE81}', '\u{FE82}', '\u{FE81}', '\u{FE82}', false), // آ
    ('\u{0623}', '\u{FE83}', '\u{FE84}', '\u{FE83}', '\u{FE84}', false), // أ
    ('\u{0624}', '\u{FE85}', '\u{FE86}', '\u{FE85}', '\u{FE86}', false), // ؤ
    ('\u{0625}', '\u{FE87}', '\u{FE88}', '\u{FE87}', '\u{FE88}', false), // إ
    ('\u{0626}', '\u{FE89}', '\u{FE8A}', '\u{FE8B}', '\u{FE8C}', true),  // ئ
    ('\u{0627}', '\u{FE8D}', '\u{FE8E}', '\u{FE8D}', '\u{FE8E}', false), // ا
    ('\u{0628}', '\u{FE8F}', '\u{FE90}', '\u{FE91}', '\u{FE92}', true),  // ب
    ('\u{067E}', '\u{FB56}', '\u{FB57}', '\u{FB58}', '\u{FB59}', true),  // پ
    ('\u{0629}', '\u{FE93}', '\u{FE94}', '\u{FE93}', '\u{FE94}', false), // ة
    ('\u{062A}', '\u{FE95}', '\u{FE96}', '\u{FE97}', '\u{FE98}', true),  // ت
    ('\u{062B}', '\u{FE99}', '\u{FE9A}', '\u{FE9B}', '\u{FE9C}', true),  // ث
    ('\u{062C}', '\u{FE9D}', '\u{FE9E}', '\u{FE9F}', '\u{FEA0}', true),  // ج
    ('\u{0686}', '\u{FB7A}', '\u{FB7B}', '\u{FB7C}', '\u{FB7D}', true),  // چ
    ('\u{062D}', '\u{FEA1}', '\u{FEA2}', '\u{FEA3}', '\u{FEA4}', true),  // ح
    ('\u{062E}', '\u{FEA5}', '\u{FEA6}', '\u{FEA7}', '\u{FEA8}', true),  // خ
    ('\u{062F}', '\u{FEA9}', '\u{FEAA}', '\u{FEA9}', '\u{FEAA}', false), // د
    ('\u{0630}', '\u{FEAB}', '\u{FEAC}', '\u{FEAB}', '\u{FEAC}', false), // ذ
    ('\u{0631}', '\u{FEAD}', '\u{FEAE}', '\u{FEAD}', '\u{FEAE}', false), // ر
    ('\u{0632}', '\u{FEAF}', '\u{FEB0}', '\u{FEAF}', '\u{FEB0}', false), // ز
    ('\u{0698}', '\u{FB8A}', '\u{FB8B}', '\u{FB8A}', '\u{FB8B}', false), // ژ
    ('\u{0633}', '\u{FEB1}', '\u{FEB2}', '\u{FEB3}', '\u{FEB4}', true),  // س
    ('\u{0634}', '\u{FEB5}', '\u{FEB6}', '\u{FEB7}', '\u{FEB8}', true),  // ش
    ('\u{0635}', '\u{FEB9}', '\u{FEBA}', '\u{FEBB}', '\u{FEBC}', true),  // ص
    ('\u{0636}', '\u{FEBD}', '\u{FEBE}', '\u{FEBF}', '\u{FEC0}', true),  // ض
    ('\u{0637}', '\u{FEC1}', '\u{FEC2}', '\u{FEC3}', '\u{FEC4}', true),  // ط
    ('\u{0638}', '\u{FEC5}', '\u{FEC6}', '\u{FEC7}', '\u{FEC8}', true),  // ظ
    ('\u{0639}', '\u{FEC9}', '\u{FECA}', '\u{FECB}', '\u{FECC}', true),  // ع
    ('\u{063A}', '\u{FECD}', '\u{FECE}', '\u{FECF}', '\u{FED0}', true),  // غ
    ('\u{0640}', '\u{0640}', '\u{0640}', '\u{0640}', '\u{0640}', true),  // ـ tatweel
    ('\u{0641}', '\u{FED1}', '\u{FED2}', '\u{FED3}', '\u{FED4}', true),  // ف
    ('\u{0642}', '\u{FED5}', '\u{FED6}', '\u{FED7}', '\u{FED8}', true),  // ق
    ('\u{06A9}', '\u{FB8E}', '\u{FB8F}', '\u{FB90}', '\u{FB91}', true),  // ک Persian Kaf
    ('\u{0643}', '\u{FED9}', '\u{FEDA}', '\u{FEDB}', '\u{FEDC}', true),  // ك Arabic Kaf
    ('\u{06AF}', '\u{FB92}', '\u{FB93}', '\u{FB94}', '\u{FB95}', true),  // گ
    ('\u{0644}', '\u{FEDD}', '\u{FEDE}', '\u{FEDF}', '\u{FEE0}', true),  // ل
    ('\u{0645}', '\u{FEE1}', '\u{FEE2}', '\u{FEE3}', '\u{FEE4}', true),  // م
    ('\u{0646}', '\u{FEE5}', '\u{FEE6}', '\u{FEE7}', '\u{FEE8}', true),  // ن
    ('\u{0647}', '\u{FEE9}', '\u{FEEA}', '\u{FEEB}', '\u{FEEC}', true),  // ه
    ('\u{0648}', '\u{FEED}', '\u{FEEE}', '\u{FEED}', '\u{FEEE}', false), // و
    ('\u{06CC}', '\u{FBFC}', '\u{FBFD}', '\u{FBFE}', '\u{FBFF}', true),  // ی Persian Yeh
    ('\u{064A}', '\u{FEF1}', '\u{FEF2}', '\u{FEF3}', '\u{FEF4}', true),  // ي Arabic Yeh
    ('\u{0649}', '\u{FEEF}', '\u{FEF0}', '\u{FEEF}', '\u{FEF0}', false), // ى
];

fn lookup_shape(c: char) -> Option<(char, char, char, char, bool)> {
    for &(base, iso, fin, ini, med, joins_next) in SHAPING_TABLE {
        if base == c {
            return Some((iso, fin, ini, med, joins_next));
        }
    }
    None
}

fn is_persian_or_arabic_digit(c: char) -> bool {
    matches!(c as u32, 0x0660..=0x0669 | 0x06F0..=0x06F9)
}

fn is_rtl_char(c: char) -> bool {
    if is_persian_or_arabic_digit(c) {
        return false;
    }
    matches!(
        c as u32,
        0x0600..=0x06FF
            | 0x0750..=0x077F
            | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF
    )
}

fn is_transparent_mark(c: char) -> bool {
    matches!(c as u32, 0x064B..=0x065F | 0x0670 | 0x200C | 0x200D)
}

fn lam_alef_ligature(next: char, prev_joins: bool) -> Option<char> {
    match (next, prev_joins) {
        ('\u{0622}', false) => Some('\u{FEF5}'), // لآ isolated
        ('\u{0622}', true) => Some('\u{FEF6}'),  // لآ final
        ('\u{0623}', false) => Some('\u{FEF7}'), // لأ isolated
        ('\u{0623}', true) => Some('\u{FEF8}'),  // لأ final
        ('\u{0625}', false) => Some('\u{FEF9}'), // لإ isolated
        ('\u{0625}', true) => Some('\u{FEFA}'),  // لإ final
        ('\u{0627}', false) => Some('\u{FEFB}'), // لا isolated
        ('\u{0627}', true) => Some('\u{FEFC}'),  // لا final
        _ => None,
    }
}

fn mirror_bracket(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        _ => c,
    }
}

/// Shapes a logical Persian/Arabic string into visual presentation-form glyphs
/// suitable for `egui`'s left-to-right text renderer, keeping embedded LTR runs
/// (such as `Sketchfab`, `Fab`, `glTF`, `FBX`, ASCII & Persian digits, and paths) intact.
pub fn shape_persian_visual(input: &str) -> String {
    if !input.chars().any(is_rtl_char) {
        return input.to_string();
    }
    input
        .split('\n')
        .map(shape_single_line_rtl)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Wraps long Persian text in *logical* word order first, then shapes each visual line
/// independently so wrapped sentences never read bottom-to-top inside `egui`.
pub fn wrap_and_shape_persian(input: &str, max_chars_per_line: usize) -> Vec<String> {
    if max_chars_per_line == 0 {
        return vec![shape_persian_visual(input)];
    }
    let mut lines = Vec::new();
    for para in input.split('\n') {
        let mut current = String::new();
        let mut cur_len = 0usize;
        for word in para.split_whitespace() {
            let w_len = word.chars().count();
            if cur_len > 0 && cur_len + 1 + w_len > max_chars_per_line {
                lines.push(shape_persian_visual(&current));
                current.clear();
                cur_len = 0;
            }
            if cur_len > 0 {
                current.push(' ');
                cur_len += 1;
            }
            current.push_str(word);
            cur_len += w_len;
        }
        if !current.is_empty() || lines.is_empty() {
            lines.push(shape_persian_visual(&current));
        }
    }
    lines
}

fn shape_single_line_rtl(line: &str) -> String {
    if !line.chars().any(is_rtl_char) {
        return line.to_string();
    }

    // Step 1: Contextual Arabic/Persian joining in logical order
    let chars: Vec<char> = line.chars().collect();
    let mut shaped_logical: Vec<char> = Vec::with_capacity(chars.len());
    let mut prev_joins = false;
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '\u{200C}' {
            prev_joins = false;
            i += 1;
            continue;
        }
        if is_transparent_mark(ch) {
            i += 1;
            continue;
        }

        // Lam-Alef ligature check (`ل` followed by `ا / آ / أ / إ`)
        if ch == '\u{0644}' && i + 1 < chars.len() {
            if let Some(lig) = lam_alef_ligature(chars[i + 1], prev_joins) {
                shaped_logical.push(lig);
                prev_joins = false;
                i += 2;
                continue;
            }
        }

        if let Some((iso, fin, ini, med, this_joins_next)) = lookup_shape(ch) {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '\u{200C}' && is_transparent_mark(chars[j]) {
                j += 1;
            }
            let next_joins_right = j < chars.len()
                && chars[j] != '\u{200C}'
                && lookup_shape(chars[j]).is_some();

            let connect_next = this_joins_next && next_joins_right;
            let glyph = match (prev_joins, connect_next) {
                (false, false) => iso,
                (true, false) => fin,
                (false, true) => ini,
                (true, true) => med,
            };
            shaped_logical.push(glyph);
            prev_joins = connect_next;
        } else {
            shaped_logical.push(ch);
            prev_joins = false;
        }
        i += 1;
    }

    // Step 2: Partition into RTL vs LTR runs so embedded Latin words, paths,
    // and multi-digit ASCII or Persian/Arabic numbers never reverse.
    #[derive(Clone)]
    struct Run {
        is_rtl: bool,
        chars: Vec<char>,
    }

    let mut runs: Vec<Run> = Vec::new();
    for ch in shaped_logical {
        let strong_ltr = ch.is_ascii_alphanumeric()
            || is_persian_or_arabic_digit(ch)
            || matches!(ch, '/' | '\\' | '_' | '.' | '-' | '+' | '%' | '@');
        let strong_rtl = is_rtl_char(ch);

        let run_rtl = if strong_rtl {
            true
        } else if strong_ltr {
            false
        } else {
            runs.last().map(|r| r.is_rtl).unwrap_or(true)
        };

        if let Some(last) = runs.last_mut() {
            if last.is_rtl == run_rtl {
                last.chars.push(ch);
                continue;
            }
            if !last.is_rtl && run_rtl {
                // Pull trailing neutral separators back into the RTL run so words keep natural spacing
                let mut trailing_ws = Vec::new();
                while last
                    .chars
                    .last()
                    .is_some_and(|c| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ':' | '.' | '-'))
                {
                    trailing_ws.push(last.chars.pop().unwrap());
                }
                trailing_ws.reverse();
                // If we drained an entire LTR run (unlikely), skip pushing empty
                if last.chars.is_empty() {
                    runs.pop();
                }
                let mut new_chars = trailing_ws;
                new_chars.push(ch);
                runs.push(Run {
                    is_rtl: true,
                    chars: new_chars,
                });
                continue;
            }
        }
        runs.push(Run {
            is_rtl: run_rtl,
            chars: vec![ch],
        });
    }

    // Step 3: Emit runs in reverse order (RTL paragraph), reversing characters only inside RTL runs
    let mut out = String::with_capacity(line.len());
    for run in runs.into_iter().rev() {
        if run.is_rtl {
            for ch in run.chars.into_iter().rev() {
                out.push(mirror_bracket(ch));
            }
        } else {
            for ch in run.chars {
                out.push(ch);
            }
        }
    }
    out
}

/// Custom font family name for bold headings, brand title, and primary CTAs.
pub const BOLD_FONT_FAMILY: &str = "bold_ui";

/// Loads a modern Unicode TTF font supporting Arabic/Persian Presentation Forms-A/B
/// along with a matching bold weight if available.
/// Returns `true` if a Persian-capable font was installed into `egui`.
pub fn configure_unicode_fonts(ctx: &eframe::egui::Context) -> bool {
    let regular_candidates: &[&str] = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
    ];
    let bold_candidates: &[&str] = &[
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\tahomabd.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSansBold.ttf",
    ];

    let mut regular_bytes = None;
    for path_str in regular_candidates {
        let p = Path::new(path_str);
        if p.is_file() {
            if let Ok(bytes) = std::fs::read(p) {
                regular_bytes = Some(bytes);
                break;
            }
        }
    }

    let Some(reg) = regular_bytes else {
        return false;
    };

    let mut bold_bytes = None;
    for path_str in bold_candidates {
        let p = Path::new(path_str);
        if p.is_file() {
            if let Ok(bytes) = std::fs::read(p) {
                bold_bytes = Some(bytes);
                break;
            }
        }
    }

    let mut fonts = eframe::egui::FontDefinitions::default();
    fonts.font_data.insert(
        "system_unicode".to_owned(),
        eframe::egui::FontData::from_owned(reg),
    );
    fonts
        .families
        .entry(eframe::egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "system_unicode".to_owned());
    fonts
        .families
        .entry(eframe::egui::FontFamily::Monospace)
        .or_default()
        .push("system_unicode".to_owned());

    let bold_key = if let Some(b) = bold_bytes {
        fonts.font_data.insert(
            "system_unicode_bold".to_owned(),
            eframe::egui::FontData::from_owned(b),
        );
        "system_unicode_bold".to_owned()
    } else {
        "system_unicode".to_owned()
    };

    fonts.families.insert(
        eframe::egui::FontFamily::Name(BOLD_FONT_FAMILY.into()),
        vec![bold_key, "system_unicode".to_owned()],
    );

    ctx.set_fonts(fonts);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_persian_connected_letters_and_preserves_ltr_tokens() {
        let shaped = shape_persian_visual("دانلود مدل glTF");
        assert!(shaped.contains("glTF"));
        assert!(shaped.contains('\u{FEE3}'));
        assert!(shaped.contains('\u{FEAA}'));
    }

    #[test]
    fn preserves_persian_and_ascii_multi_digit_numbers() {
        let shaped_fa = shape_persian_visual("تعداد ۱۲۳ فایل");
        assert!(shaped_fa.contains("۱۲۳"), "Persian digits reversed in: {shaped_fa}");
        let shaped_en = shape_persian_visual("نسخه 2.5 با 48 تکسچر");
        assert!(shaped_en.contains("2.5"), "Version reversed in: {shaped_en}");
        assert!(shaped_en.contains("48"), "Number reversed in: {shaped_en}");
    }

    #[test]
    fn wraps_persian_lines_logically_before_shaping() {
        let lines = wrap_and_shape_persian("این یک متن آزمایشی برای بررسی شکستن خط است", 18);
        assert!(lines.len() >= 2);
    }
}
