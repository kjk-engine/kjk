//! TXI: plain-text texture settings, either a `.txi` resource or text after
//! a TPC's pixel data. One setting per line: a keyword, then its values.
//! A few keywords (`upperleftcoords`, `lowerrightcoords`) take a count and
//! that many following lines.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Txi {
    /// In file order; keywords lowercased, values as written.
    pub settings: Vec<(String, Vec<String>)>,
    /// Multi-line blocks: keyword and its lines, each split into words.
    pub blocks: Vec<(String, Vec<Vec<String>>)>,
}

const BLOCK_KEYWORDS: &[&str] = &["upperleftcoords", "lowerrightcoords"];

impl Txi {
    pub fn parse(bytes: &[u8]) -> Txi {
        let raw = String::from_utf8_lossy(bytes);
        let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let mut lines = text
            .split(['\n', '\r', '\0'])
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("//"));
        let mut txi = Txi::default();
        while let Some(line) = lines.next() {
            let mut words = line.split_whitespace();
            let Some(keyword) = words.next() else {
                continue;
            };
            let keyword = keyword.to_ascii_lowercase();
            let values: Vec<String> = words.map(str::to_string).collect();
            if BLOCK_KEYWORDS.contains(&keyword.as_str())
                && let Some(count) = values.first().and_then(|v| v.parse::<usize>().ok())
            {
                let rows = lines
                    .by_ref()
                    .take(count)
                    .map(|row| row.split_whitespace().map(str::to_string).collect())
                    .collect();
                txi.blocks.push((keyword, rows));
                continue;
            }
            txi.settings.push((keyword, values));
        }
        txi
    }

    /// The last value list for a keyword (later lines override earlier ones).
    pub fn get(&self, keyword: &str) -> Option<&[String]> {
        self.settings
            .iter()
            .rev()
            .find(|(key, _)| key == keyword)
            .map(|(_, values)| values.as_slice())
    }

    pub fn number(&self, keyword: &str) -> Option<f32> {
        self.get(keyword)?.first()?.parse().ok()
    }

    /// Flip-book grid and frame rate: `proceduretype cycle` with `numx > 0`,
    /// `numy > 0`, more than one frame, and positive `fps` (defaulting to
    /// `1.0` when `fps` is omitted).
    pub fn cycle(&self) -> Option<(u32, u32, f32)> {
        let procedure = self.get("proceduretype")?.first()?;
        if !procedure.eq_ignore_ascii_case("cycle") {
            return None;
        }
        let x = self.number("numx")? as u32;
        let y = self.number("numy")? as u32;
        let fps = self.number("fps").unwrap_or(1.0);
        (x > 0 && y > 0 && x.saturating_mul(y) > 1 && fps > 0.0 && fps.is_finite())
            .then_some((x, y, fps))
    }

    /// Frames of a flip-book texture (`proceduretype cycle`).
    pub fn cycle_frames(&self) -> Option<(u32, u32)> {
        self.cycle().map(|(x, y, _)| (x, y))
    }

    /// Whether this TXI sets `blending additive` (case-sensitive as xoreos and
    /// `collision_odyssey` match it). Additive meshes are skipped during solid
    /// room collision construction, so flipping this flag affects simulation.
    pub fn is_additive(&self) -> bool {
        self.get("blending")
            .is_some_and(|values| values.join(" ") == "additive")
    }
}
