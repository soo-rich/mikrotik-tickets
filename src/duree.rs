//! Durées et dates au format RouterOS.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

const MOIS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Découpe "1w2d" en `[(1, 'w'), (2, 'd')]`. `None` si le texte n'est pas une durée.
fn morceaux(texte: &str) -> Option<Vec<(u64, char)>> {
    let mut resultat = Vec::new();
    let mut nombre = String::new();
    for c in texte.trim().chars() {
        match c.to_ascii_lowercase() {
            c if c.is_ascii_digit() => nombre.push(c),
            c if "wdhms".contains(c) => {
                resultat.push((nombre.parse().ok()?, c));
                nombre.clear();
            }
            _ => return None,
        }
    }
    (nombre.is_empty() && !resultat.is_empty()).then_some(resultat)
}

/// Convertit "1d", "4w2d" ou "5h" en secondes.
pub fn secondes(texte: &str) -> Option<u64> {
    morceaux(texte)?.into_iter().try_fold(0u64, |total, (n, unite)| {
        let facteur = match unite {
            'w' => 604_800,
            'd' => 86_400,
            'h' => 3_600,
            'm' => 60,
            _ => 1,
        };
        total.checked_add(n.checked_mul(facteur)?)
    })
}

/// "7d" → "7 jours", pour les tickets et les tableaux. Un texte inconnu est rendu tel quel.
pub fn en_francais(texte: &str) -> String {
    let Some(morceaux) = morceaux(texte) else {
        return texte.to_string();
    };
    morceaux
        .into_iter()
        .map(|(n, unite)| {
            let mot = match unite {
                'w' => "semaine",
                'd' => "jour",
                'h' => "heure",
                'm' => "min",
                _ => "s",
            };
            let pluriel = if n > 1 && mot.len() > 3 { "s" } else { "" };
            format!("{n} {mot}{pluriel}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lit "dec/25/2026" (ancien format RouterOS) ou "2026-12-25" (depuis la version 7.10).
pub fn lire_date(texte: &str) -> Option<NaiveDate> {
    if let Ok(date) = NaiveDate::parse_from_str(texte, "%Y-%m-%d") {
        return Some(date);
    }
    let mut parties = texte.split('/');
    let mois = parties.next()?.to_ascii_lowercase();
    let jour = parties.next()?.parse().ok()?;
    let annee = parties.next()?.parse().ok()?;
    let mois = MOIS.iter().position(|m| *m == mois)? as u32 + 1;
    NaiveDate::from_ymd_opt(annee, mois, jour)
}

/// Propriétaire des ventes d'un mois, tel que Mikhmon l'écrit sur le routeur : "dec2026".
pub fn proprietaire_du_mois(annee: i32, mois: u32) -> String {
    format!("{}{annee}", MOIS[(mois as usize - 1) % 12])
}

/// Date d'expiration écrite au début du commentaire d'un compte, s'il y en a une.
pub fn expiration(commentaire: &str) -> Option<NaiveDateTime> {
    let mut mots = commentaire.split_whitespace();
    let date = lire_date(mots.next()?)?;
    let heure = NaiveTime::parse_from_str(mots.next()?, "%H:%M:%S").ok()?;
    Some(date.and_time(heure))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durees() {
        assert_eq!(secondes("1d"), Some(86_400));
        assert_eq!(secondes("4w2d"), Some(30 * 86_400));
        assert_eq!(secondes("1h30m"), Some(5_400));
        for mauvais in ["", "d", "12", "1x", "5h3", "99999999999999999999d"] {
            assert_eq!(secondes(mauvais), None, "{mauvais}");
        }
    }

    #[test]
    fn francais() {
        assert_eq!(en_francais("1d"), "1 jour");
        assert_eq!(en_francais("7d"), "7 jours");
        assert_eq!(en_francais("1h30m"), "1 heure 30 min");
        assert_eq!(en_francais("abc"), "abc");
    }

    #[test]
    fn deux_formats_de_date() {
        let attendu = NaiveDate::from_ymd_opt(2026, 12, 25);
        assert_eq!(lire_date("dec/25/2026"), attendu);
        assert_eq!(lire_date("2026-12-25"), attendu);
        assert_eq!(lire_date("vc-391-12.25.26-"), None);
    }

    #[test]
    fn expiration_dans_le_commentaire() {
        let e = expiration("jan/02/2027 08:30:00 X").unwrap();
        assert_eq!(e.to_string(), "2027-01-02 08:30:00");
        assert!(expiration("2027-01-02 08:30:00").is_some());
        assert_eq!(expiration("vc-391-12.25.26-marché"), None);
    }

    #[test]
    fn mois_routeros() {
        assert_eq!(proprietaire_du_mois(2026, 12), "dec2026");
    }
}
