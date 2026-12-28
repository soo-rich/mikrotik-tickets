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

/// Durée saisie à la main : "24 heures", "7 jours", "1 mois" ou "1d". Rendue au format RouterOS.
pub fn depuis_francais(texte: &str) -> Option<String> {
    let texte = texte.trim().to_lowercase();
    if secondes(&texte).is_some() {
        return Some(texte);
    }
    let mut resultat = String::new();
    let mut reste = texte.as_str();
    while !reste.is_empty() {
        let fin = reste.find(|c: char| !c.is_ascii_digit())?;
        let nombre: u64 = reste[..fin].parse().ok()?;
        let suite = reste[fin..].trim_start();
        let fin = suite.find(|c: char| !c.is_alphabetic()).unwrap_or(suite.len());
        let (nombre, unite) = match &suite[..fin] {
            "s" | "sec" | "seconde" | "secondes" => (nombre, 's'),
            "m" | "min" | "minute" | "minutes" => (nombre, 'm'),
            "h" | "heure" | "heures" => (nombre, 'h'),
            "j" | "d" | "jour" | "jours" => (nombre, 'd'),
            "w" | "semaine" | "semaines" => (nombre, 'w'),
            "mois" => (nombre.checked_mul(30)?, 'd'),
            _ => return None,
        };
        resultat += &format!("{nombre}{unite}");
        reste = suite[fin..].trim_start();
    }
    secondes(&resultat).map(|_| resultat)
}

/// Temps restant, court : "5 h 12" ou "4 j 3 h".
pub fn courte(secondes: u64) -> String {
    let (jours, heures, minutes) =
        (secondes / 86_400, secondes % 86_400 / 3_600, secondes % 3_600 / 60);
    if jours > 0 {
        format!("{jours} j {heures} h")
    } else {
        format!("{heures} h {minutes:02}")
    }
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
    fn saisie_en_francais() {
        for (saisie, attendu) in [
            ("24 heures", "24h"), ("7 jours", "7d"), ("1 mois", "30d"), ("1d", "1d"),
            ("1 semaine 2 jours", "1w2d"), ("2h30m", "2h30m"), ("30min", "30m"),
        ] {
            assert_eq!(depuis_francais(saisie).as_deref(), Some(attendu), "{saisie}");
        }
        // Ce qui est affiché dans le formulaire se relit à l'identique.
        for d in ["1d", "24h", "4w2d", "30m", "1h30m"] {
            assert_eq!(depuis_francais(&en_francais(d)).as_deref(), Some(d));
        }
        for faux in ["", "jours", "12", "3 lunes", "-1 jour"] {
            assert_eq!(depuis_francais(faux), None, "{faux}");
        }
        assert_eq!(courte(18_720), "5 h 12");
        assert_eq!(courte(356_400), "4 j 3 h");
    }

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
