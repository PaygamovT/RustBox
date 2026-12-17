//! App-console profiles: `program.exe: Label=keys; Label=keys; dial=left,right`.

use super::keys::Combo;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub app: String,
    /// `(label, keys)` in order; the phone shows them as keys.
    pub keys: Vec<(String, String)>,
    /// `(counter-clockwise, clockwise)` key strings of the dial.
    pub dial: Option<(String, String)>,
}

pub fn parse_profiles(lines: &[String]) -> Vec<Profile> {
    lines
        .iter()
        .filter_map(|l| {
            let (app, rest) = l.split_once(':')?;
            let app = app.trim().to_ascii_lowercase();
            if app.is_empty() {
                return None;
            }
            let mut keys = Vec::new();
            let mut dial = None;
            for part in rest.split(';') {
                let Some((k, v)) = part.split_once('=') else { continue };
                let (k, v) = (k.trim(), v.trim());
                if k.eq_ignore_ascii_case("dial") {
                    if let Some((l, r)) = v.split_once(',') {
                        if !l.trim().is_empty() && !r.trim().is_empty() {
                            dial = Some((l.trim().to_string(), r.trim().to_string()));
                        }
                    }
                } else if !k.is_empty() && !v.is_empty() {
                    keys.push((k.to_string(), v.to_string()));
                }
            }
            Some(Profile { app, keys, dial })
        })
        .collect()
}

/// The profile for the foreground program (exact name, case-insensitive), else `*`.
pub fn pick<'a>(profiles: &'a [Profile], exe: &str) -> Option<&'a Profile> {
    let exe = exe.to_ascii_lowercase();
    profiles
        .iter()
        .find(|p| p.app == exe)
        .or_else(|| profiles.iter().find(|p| p.app == "*"))
}

/// Combos of one profile slot or dial direction.
pub fn combo_of(p: &Profile, slot: Option<usize>, dial: Option<&str>) -> Option<anyhow::Result<Combo>> {
    if let Some(i) = slot {
        return p.keys.get(i).map(|(_, k)| Combo::parse(k));
    }
    match (dial, &p.dial) {
        (Some("left"), Some((l, _))) => Some(Combo::parse(l)),
        (Some("right"), Some((_, r))) => Some(Combo::parse(r)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_picks() {
        let ps = parse_profiles(&[
            "Photoshop.exe: Brush=b; Undo=ctrl+z; dial=[,]".into(),
            "*: Mute=mute".into(),
            "garbage".into(),
        ]);
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].keys.len(), 2);
        assert_eq!(ps[0].dial, Some(("[".into(), "]".into())));
        assert_eq!(pick(&ps, "PHOTOSHOP.EXE").unwrap().app, "photoshop.exe");
        assert_eq!(pick(&ps, "other.exe").unwrap().app, "*");
        let c = combo_of(&ps[0], None, Some("right")).unwrap().unwrap();
        assert_eq!(c.0, [0xDD]);
        assert!(combo_of(&ps[0], Some(9), None).is_none());
    }
}
