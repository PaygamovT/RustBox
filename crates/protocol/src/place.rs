//! A place chosen in the editor: `<label>@<latitude>,<longitude>`, e.g.
//! `Busan, South Korea@35.1017,129.03`. Text without coordinates is a city name that the agent
//! looks up.

/// A place with coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// Everything before the `@`, e.g. `Busan, South Korea`.
    pub label: String,
    pub lat: f64,
    pub lon: f64,
}

impl Place {
    /// The label up to the first comma: what widgets have room for.
    pub fn short(&self) -> &str {
        self.label.split(',').next().unwrap_or("").trim()
    }
}

/// `59.43, 24.74` -> `(59.43, 24.74)` when both are valid coordinates.
pub fn parse_coords(text: &str) -> Option<(f64, f64)> {
    let (a, b) = text.split_once(',')?;
    let (lat, lon) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

/// Parse a chosen place; `None` for a plain city name or bare coordinates.
pub fn parse_place(text: &str) -> Option<Place> {
    let (label, coords) = text.rsplit_once('@')?;
    let (lat, lon) = parse_coords(coords)?;
    let label = label.trim();
    (!label.is_empty()).then(|| Place {
        label: label.to_string(),
        lat,
        lon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_place_has_a_name_and_coordinates() {
        let p = parse_place("Пусан, Республика Корея@35.1017,129.03").unwrap();
        assert_eq!(p.short(), "Пусан");
        assert_eq!((p.lat, p.lon), (35.1017, 129.03));
        assert_eq!(parse_place("a@b@1,2").unwrap().label, "a@b");
    }

    #[test]
    fn other_texts_are_not_places() {
        for t in ["Busan", "35.1,129.0", "@35.1,129.0", "x@95,0", "x@nope", ""] {
            assert_eq!(parse_place(t), None, "{t}");
        }
        assert_eq!(parse_coords("59.4, 24.7"), Some((59.4, 24.7)));
        assert_eq!(parse_coords("95,0"), None);
        assert_eq!(parse_coords("NaN,0"), None);
        assert_eq!(parse_coords("Paris"), None);
    }
}
