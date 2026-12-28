//! Journal : ce que dit le routeur, et ce que l'application y a fait.

use super::*;
use crate::{duree, hotspot};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Genre {
    Connexion,
    Ticket,
    Alerte,
}

impl Genre {
    fn cle(self) -> &'static str {
        match self {
            Genre::Connexion => "connexion",
            Genre::Ticket => "ticket",
            Genre::Alerte => "alerte",
        }
    }

    fn texte(self) -> &'static str {
        match self {
            Genre::Connexion => "Connexion",
            Genre::Ticket => "Ticket",
            Genre::Alerte => "Alerte",
        }
    }
}

struct Evenement {
    moment: NaiveDateTime,
    genre: Genre,
    texte: String,
}

page!(PageJournal, "bureau/journal.html", "mobile/journal.html" {
    evenements: Vec<Evenement>,
});

pub async fn page(ctx: Contexte) -> Page {
    let evenements = lire(&ctx).await?;
    afficher(PageJournal { cadre: ctx.cadre("Journal", "journal"), evenements })
}

pub async fn export(ctx: Contexte) -> Page {
    let mut csv = String::from("\u{feff}date;heure;type;evenement\n");
    for e in lire(&ctx).await? {
        csv += &texte::ligne_csv(&[
            &e.moment.format("%Y-%m-%d").to_string(),
            &e.moment.format("%H:%M:%S").to_string(),
            e.genre.texte(),
            &e.texte,
        ]);
    }
    Ok(ventes::fichier_csv("journal.csv", csv))
}

async fn lire(ctx: &Contexte) -> Result<Vec<Evenement>, ErreurWeb> {
    let routeur = ctx.routeur()?;
    let mut c = hotspot::connecter(routeur).await?;
    let maintenant = Local::now().naive_local();
    let mut evenements: Vec<Evenement> = Vec::new();
    for (heure, message) in hotspot::journal(&mut c).await? {
        if let (Some(moment), Some((genre, texte))) = (dater(&heure, maintenant), traduire(&message)) {
            evenements.push(Evenement { moment, genre, texte });
        }
    }
    let mut evenements = regrouper(evenements);
    for (moment, texte) in ctx.app.base.evenements(routeur.id)? {
        if let Ok(moment) = NaiveDateTime::parse_from_str(&moment, "%Y-%m-%d %H:%M:%S") {
            evenements.push(Evenement { moment, genre: Genre::Ticket, texte });
        }
    }
    // Tri stable : à la même seconde, l'ordre du routeur est gardé.
    evenements.sort_by_key(|e| std::cmp::Reverse(e.moment));
    Ok(evenements)
}

/// Un code faux essayé plusieurs fois de suite ne prend qu'une ligne.
fn regrouper(evenements: Vec<Evenement>) -> Vec<Evenement> {
    let mut groupes: Vec<(Evenement, usize)> = Vec::new();
    for e in evenements {
        match groupes.last_mut() {
            Some((g, n)) if e.genre == Genre::Alerte && g.genre == e.genre && g.texte == e.texte => *n += 1,
            _ => groupes.push((e, 1)),
        }
    }
    groupes
        .into_iter()
        .map(|(e, n)| if n > 1 { Evenement { texte: format!("{} ({n} fois)", e.texte), ..e } } else { e })
        .collect()
}

/// Le routeur écrit "10:01:00" pour aujourd'hui, sinon "dec/27 10:01:00", "12-27 10:01:00"
/// ou "2026-12-27 10:01:00" selon sa version.
fn dater(texte: &str, maintenant: NaiveDateTime) -> Option<NaiveDateTime> {
    let (date, heure) = texte.rsplit_once(' ').unwrap_or(("", texte));
    let heure = NaiveTime::parse_from_str(heure, "%H:%M:%S").ok()?;
    let annee = maintenant.year();
    let date = match date {
        "" => maintenant.date(),
        d => duree::lire_date(d)
            .or_else(|| duree::lire_date(&format!("{d}/{annee}")))
            .or_else(|| NaiveDate::parse_from_str(&format!("{annee}-{d}"), "%Y-%m-%d").ok())?,
    };
    let moment = date.and_time(heure);
    // Sans année, une date « future » est celle de l'an dernier.
    if moment > maintenant + chrono::Duration::days(1) {
        return moment.with_year(annee - 1);
    }
    Some(moment)
}

/// "abc42 (10.5.0.9): logged in" → (Connexion, "abc42 connecté").
/// `None` pour les étapes intermédiaires, sans intérêt ici.
fn traduire(message: &str) -> Option<(Genre, String)> {
    let message = message.trim_start_matches("->:").trim();
    let Some((client, action)) = message.split_once("): ") else {
        return Some((Genre::Alerte, message.to_string()));
    };
    let code = client.split_once(" (").map_or(client, |(code, _)| code);
    if action.starts_with("trying to log in") {
        return None;
    }
    if action.starts_with("logged in") {
        return Some((Genre::Connexion, format!("{code} connecté")));
    }
    if let Some(raison) = action.strip_prefix("logged out") {
        let raison = match raison.trim_start_matches(':').trim() {
            "" => String::new(),
            "session timeout" => ", temps écoulé".into(),
            "keepalive timeout" | "idle timeout" | "lost service" => ", appareil parti".into(),
            "user request" => ", à sa demande".into(),
            "admin reset" => ", par l'administrateur".into(),
            autre => format!(", {autre}"),
        };
        return Some((Genre::Connexion, format!("{code} déconnecté{raison}")));
    }
    if let Some(raison) = action.strip_prefix("login failed") {
        let raison = raison.trim_start_matches(':').trim();
        return Some((Genre::Alerte, match raison {
            "invalid username or password" => format!("Code inconnu essayé : {code}"),
            r if r.contains("uptime limit") => format!("Ticket épuisé essayé : {code}"),
            r if r.contains("no more sessions") => format!("Ticket déjà utilisé sur un autre appareil : {code}"),
            autre => format!("Connexion refusée à {code} : {autre}"),
        }));
    }
    Some((Genre::Alerte, format!("{code} : {action}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traduction() {
        let t = |m| traduire(m).unwrap();
        assert_eq!(t("abc42 (10.5.0.9): logged in"), (Genre::Connexion, "abc42 connecté".into()));
        assert_eq!(
            t("->: abc42 (10.5.0.9): logged out: session timeout"),
            (Genre::Connexion, "abc42 déconnecté, temps écoulé".into())
        );
        assert_eq!(
            t("zz (10.5.0.9): login failed: invalid username or password"),
            (Genre::Alerte, "Code inconnu essayé : zz".into())
        );
        assert_eq!(traduire("abc42 (10.5.0.9): trying to log in by http-chap"), None);
    }

    #[test]
    fn dates_du_routeur() {
        let maintenant = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap().and_hms_opt(12, 0, 0).unwrap();
        let d = |t| dater(t, maintenant).unwrap().to_string();
        assert_eq!(d("10:01:00"), "2026-01-02 10:01:00");
        assert_eq!(d("jan/01 10:01:00"), "2026-01-01 10:01:00");
        assert_eq!(d("12-31 10:01:00"), "2025-12-31 10:01:00");
        assert_eq!(d("2025-12-31 10:01:00"), "2025-12-31 10:01:00");
        assert_eq!(dater("n'importe quoi", maintenant), None);
    }

    #[test]
    fn repetitions() {
        let e = |texte: &str| Evenement { moment: NaiveDateTime::default(), genre: Genre::Alerte, texte: texte.into() };
        let groupes = regrouper(vec![e("a"), e("a"), e("a"), e("b")]);
        assert_eq!(groupes.iter().map(|e| e.texte.as_str()).collect::<Vec<_>>(), ["a (3 fois)", "b"]);
    }
}
