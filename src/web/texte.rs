//! Mise en forme des textes, et lecture de ce que l'utilisateur écrit.

use super::ErreurWeb;
use crate::duree;
use chrono::{Datelike, NaiveDate};
use std::fmt::Display;

/// 12500, "F" → "12 500 F"
pub fn argent(montant: impl Display, monnaie: &str) -> String {
    // `Display` accepte `i64`, `&i64`, `&&i64`... : les modèles HTML passent des références.
    let montant = montant.to_string();
    let chiffres = montant.trim_start_matches('-');
    let mut texte = String::from(if chiffres == montant { "" } else { "-" });
    for (i, c) in chiffres.chars().enumerate() {
        if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
            texte.push('\u{a0}'); // espace insécable
        }
        texte.push(c);
    }
    format!("{texte}\u{a0}{monnaie}").trim_end().to_string()
}

/// 1610612736 → "1,5 Go"
pub fn octets(n: &u64) -> String {
    let mut valeur = *n as f64;
    let mut unite = "o";
    for suivante in ["Ko", "Mo", "Go", "To"] {
        if valeur < 1024.0 {
            break;
        }
        valeur /= 1024.0;
        unite = suivante;
    }
    let texte = format!("{valeur:.1}").replace('.', ",");
    format!("{}\u{a0}{unite}", texte.trim_end_matches(",0"))
}

/// (3, "ticket créé") → "3 tickets créés"
pub fn nb(nombre: impl Display, mots: &str) -> String {
    let nombre = nombre.to_string();
    if nombre == "0" || nombre == "1" {
        return format!("{nombre} {mots}");
    }
    let mots: Vec<String> = mots.split(' ').map(|m| format!("{m}s")).collect();
    format!("{nombre} {}", mots.join(" "))
}

pub fn majuscule(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        Some(premiere) => premiere.to_uppercase().chain(lettres).collect(),
        None => String::new(),
    }
}

const JOURS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const MOIS: [&str; 12] = [
    "janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre",
    "octobre", "novembre", "décembre",
];

/// "lundi 28 décembre"
pub fn date_longue(d: NaiveDate) -> String {
    format!("{} {} {}", JOURS[d.weekday().num_days_from_monday() as usize], d.day(), nom_du_mois(d))
}

/// "lun."
pub fn jour_court(d: NaiveDate) -> String {
    format!("{}.", &JOURS[d.weekday().num_days_from_monday() as usize][..3])
}

pub fn nom_du_mois(d: NaiveDate) -> &'static str {
    MOIS[d.month0() as usize]
}

/// Débit RouterOS (envoi/réception) : "2M/2M" → "2 Mbit/s", "1M/2M" → "1/2 Mbit/s".
/// Un réglage plus compliqué est rendu tel quel.
pub fn debit(texte: &str) -> String {
    let lire = |partie: &str| {
        let (nombre, unite) = partie.split_at_checked(partie.len().checked_sub(1)?)?;
        let unite = match unite {
            "M" => "Mbit/s",
            "k" => "kbit/s",
            _ => return None,
        };
        nombre.parse::<u32>().ok().map(|n| (n, unite))
    };
    let (envoi, reception) = texte.split_once('/').unwrap_or((texte, texte));
    match (lire(envoi), lire(reception)) {
        (Some(e), Some(r)) if e == r => format!("{} {}", e.0, e.1),
        (Some(e), Some(r)) if e.1 == r.1 => format!("{}/{} {}", e.0, r.0, e.1),
        _ => texte.to_string(),
    }
}

/// L'inverse de `debit` : "2 Mbit/s" → "2M/2M". Accepte aussi l'écriture de RouterOS.
pub fn lire_debit(texte: &str) -> Result<String, ErreurWeb> {
    let texte = texte.trim();
    let faux = || ErreurWeb::saisie("Débit invalide : écrivez par exemple 2 Mbit/s, ou 1/2 Mbit/s.");
    let compact = texte.to_lowercase().replace(' ', "");
    for (fin, unite) in [("mbit/s", 'M'), ("mbps", 'M'), ("kbit/s", 'k'), ("kbps", 'k')] {
        if let Some(nombres) = compact.strip_suffix(fin) {
            let (envoi, reception) = nombres.split_once('/').unwrap_or((nombres, nombres));
            let lire = |n: &str| n.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(faux);
            return Ok(format!("{}{unite}/{}{unite}", lire(envoi)?, lire(reception)?));
        }
    }
    if texte.chars().all(|c| c.is_ascii_digit() || "kKmMgG/ ".contains(c)) {
        return Ok(texte.to_string());
    }
    Err(faux())
}

/// Vérifie une durée facultative et la rend au format RouterOS.
pub fn lire_duree(texte: &str, nom: &str) -> Result<String, ErreurWeb> {
    if texte.trim().is_empty() {
        return Ok(String::new());
    }
    duree::depuis_francais(texte).ok_or_else(|| {
        ErreurWeb::saisie(format!("{nom} invalide : écrivez par exemple 1 heure, 24 heures ou 7 jours."))
    })
}

/// Limite de données saisie en deux champs : "1,5" et "go".
pub fn lire_octets(valeur: &str, unite: &str) -> Result<u64, ErreurWeb> {
    let valeur = valeur.trim().replace(',', ".");
    if valeur.is_empty() {
        return Ok(0);
    }
    let facteur = if unite == "go" { 1_073_741_824.0 } else { 1_048_576.0 };
    match valeur.parse::<f64>() {
        Ok(n) if (0.0..=100_000.0).contains(&n) => Ok((n * facteur) as u64),
        _ => Err(ErreurWeb::saisie("Limite de données invalide.")),
    }
}

/// Une ligne de fichier CSV, pour un tableur.
pub fn ligne_csv(champs: &[&str]) -> String {
    champs.iter().map(|c| champ_csv(c)).collect::<Vec<_>>().join(";") + "\n"
}

fn champ_csv(texte: &str) -> String {
    // Un texte commençant ainsi serait exécuté comme une formule.
    let texte = if texte.starts_with(['=', '+', '-', '@']) {
        format!("'{texte}")
    } else {
        texte.to_string()
    };
    if texte.contains([';', '"', '\n']) {
        format!("\"{}\"", texte.replace('"', "\"\""))
    } else {
        texte
    }
}

/// Dessins des icônes, au trait, sur une grille de 24.
pub fn icone(nom: &str) -> String {
    let dessin = match nom {
        "routeur" => r#"<rect x="3" y="13" width="18" height="7" rx="2"/><path d="M7 16.5h.01M11 16.5h.01M8.5 9.5a5 5 0 0 1 7 0M5.5 6.5a9 9 0 0 1 13 0"/>"#,
        "ticket" => r#"<path d="M3 7h18v3.500a1.500 1.500 0 0 0 0 3V17H3v-3.500a1.500 1.500 0 0 0 0-3z"/><path d="M14 7.500v9" stroke-dasharray="2 2"/>"#,
        "parametres" => r#"<circle cx="12" cy="12" r="3"/><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.600 5.600l2.200 2.200M16.200 16.200l2.200 2.200M18.400 5.600l-2.200 2.200M7.800 16.200l-2.200 2.200"/>"#,
        "accueil" => r#"<path d="M4 11l8-7 8 7v9h-5v-6H9v6H4z"/>"#,
        "ajouter" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "horloge" => r#"<circle cx="12" cy="12" r="8.500"/><path d="M12 7v5l3.500 2"/>"#,
        "clients" => r#"<circle cx="9" cy="8" r="3.500"/><path d="M2.500 20c0-4 3-6 6.500-6s6.500 2 6.500 6M16 5a3.500 3.500 0 0 1 0 6.500M18 14.500c2.300.8 3.500 2.700 3.500 5.500"/>"#,
        "ventes" => r#"<path d="M5 20v-7M12 20V5M19 20v-10"/>"#,
        "journal" => r#"<path d="M5 6h14M5 12h14M5 18h9"/>"#,
        "menu" => r#"<path d="M4 7h16M4 12h16M4 17h16"/>"#,
        "retour" => r#"<path d="M15 5l-7 7 7 7"/>"#,
        "fermer" => r#"<path d="M6 6l12 12M18 6L6 18"/>"#,
        "points" => r#"<path d="M12 5h.01M12 12h.01M12 19h.01" stroke-width="3.500"/>"#,
        "envoyer" => r#"<path d="M12 15V4M8 8l4-4 4 4M5 13v7h14v-7"/>"#,
        "imprimer" => r#"<path d="M7 9V4h10v5M7 17H4V9h16v8h-3"/><rect x="7" y="14" width="10" height="6"/>"#,
        _ => "",
    };
    format!(
        r#"<svg class="icone" aria-hidden="true" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{dessin}</svg>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mise_en_forme() {
        assert_eq!(argent(1234567, "F"), "1\u{a0}234\u{a0}567\u{a0}F");
        assert_eq!(argent(100, ""), "100");
        assert_eq!(argent(-2500, "F"), "-2\u{a0}500\u{a0}F");
        assert_eq!(octets(&0), "0\u{a0}o");
        assert_eq!(octets(&1_610_612_736), "1,5\u{a0}Go");
        assert_eq!(lire_octets("1,5", "go").unwrap(), 1_610_612_736);
        assert!(lire_octets("-1", "go").is_err());
        assert_eq!(nb(1, "ticket créé"), "1 ticket créé");
        assert_eq!(nb(3, "ticket créé"), "3 tickets créés");
        assert_eq!(majuscule("élodie"), "Élodie");
        let lundi = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        assert_eq!(date_longue(lundi), "lundi 28 décembre");
        assert_eq!(jour_court(lundi), "lun.");
    }

    #[test]
    fn debits() {
        for (routeur, lisible) in [("2M/2M", "2 Mbit/s"), ("1M/2M", "1/2 Mbit/s"), ("512k/512k", "512 kbit/s")] {
            assert_eq!(debit(routeur), lisible);
            assert_eq!(lire_debit(lisible).unwrap(), routeur);
        }
        for brut in ["", "512k/2M", "1M/2M 2M/4M 1M/1M 10/10"] {
            assert_eq!(debit(brut), brut);
            assert_eq!(lire_debit(brut).unwrap(), brut);
        }
        assert!(lire_debit("rapide").is_err());
        assert!(lire_debit("0 Mbit/s").is_err());
    }

    #[test]
    fn csv_protege() {
        assert_eq!(ligne_csv(&["a;b", "=1+1", "abc"]), "\"a;b\";'=1+1;abc\n");
    }
}
