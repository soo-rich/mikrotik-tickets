//! Rapports de ventes, à partir de la copie locale mise à jour depuis le routeur.

use super::*;
use crate::{
    base::{Total, Vente},
    duree, hotspot,
};
use axum::extract::Query;
use chrono::{Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, Timelike};
use serde::Deserialize;

/// Vrai si la dernière mise à jour date de plus de 10 minutes.
pub(super) fn a_synchroniser(app: &App, routeur: i64) -> Result<bool, ErreurWeb> {
    let derniere = app.base.derniere_synchro(routeur)?;
    Ok(derniere.is_none_or(|d| (Local::now() - d).num_minutes().abs() >= 10))
}

/// Copie les nouvelles ventes du routeur dans la base. Renvoie le nombre d'ajouts.
pub(super) async fn synchroniser(app: &App, routeur: &Routeur) -> Result<usize, ErreurWeb> {
    let mut mois = Vec::new();
    // La première fois, on lit tout. Ensuite, seulement les mois depuis la dernière lecture.
    if let Some(derniere) = app.base.derniere_synchro(routeur.id)? {
        let mut jour = (derniere - chrono::Duration::days(1)).date_naive();
        let fin = Local::now().date_naive();
        while (jour.year(), jour.month()) <= (fin.year(), fin.month()) {
            mois.push(duree::proprietaire_du_mois(jour.year(), jour.month()));
            jour = jour + Months::new(1);
        }
    }
    let mut c = hotspot::connecter(routeur).await?;
    let ventes = hotspot::ventes(&mut c, &mois).await?;
    let ajouts = app.base.ajouter_ventes(routeur.id, &ventes)?;
    app.base.noter_synchro(routeur.id)?;
    Ok(ajouts)
}

#[derive(Deserialize)]
pub struct Automatique {
    #[serde(default)]
    auto: bool,
}

pub async fn synchroniser_page(ctx: Contexte, Query(q): Query<Automatique>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let app = ctx.app.clone();
    let id = routeur.id;
    let ajouts = jusqu_au_bout(async move { synchroniser(&app, &routeur).await }).await??;
    if q.auto {
        return Ok(StatusCode::NO_CONTENT.into_response()); // appelé par app.js
    }
    let texte = match ajouts {
        0 => "Aucune nouvelle vente.".to_string(),
        n => format!("{}.", nb(n, "vente ajoutée")),
    };
    Ok(ctx.aller(&format!("/r/{id}/ventes"), texte))
}

// --- Périodes ---

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Periode {
    Jour,
    Semaine,
    /// Premier jour du mois.
    Mois(NaiveDate),
}

impl Periode {
    /// "jour", "semaine" ou "2026-12".
    fn lire(texte: &str) -> Result<Periode, ErreurWeb> {
        match texte {
            "jour" => Ok(Periode::Jour),
            "" | "semaine" => Ok(Periode::Semaine),
            mois => NaiveDate::parse_from_str(&format!("{mois}-01"), "%Y-%m-%d")
                .map(Periode::Mois)
                .map_err(|_| ErreurWeb::saisie("Période invalide.")),
        }
    }

    fn cle(&self) -> String {
        match self {
            Periode::Jour => "jour".into(),
            Periode::Semaine => "semaine".into(),
            Periode::Mois(premier) => premier.format("%Y-%m").to_string(),
        }
    }

    /// Premier et dernier jour compris.
    pub fn limites(&self, aujourdhui: NaiveDate) -> (NaiveDate, NaiveDate) {
        match self {
            Periode::Jour => (aujourdhui, aujourdhui),
            Periode::Semaine => (aujourdhui - Days::new(6), aujourdhui),
            Periode::Mois(premier) => (*premier, *premier + Months::new(1) - Days::new(1)),
        }
    }

    fn titre(&self, aujourdhui: NaiveDate) -> String {
        match self {
            Periode::Jour => "Vendu aujourd’hui".into(),
            Periode::Semaine => "Vendu en 7 jours".into(),
            Periode::Mois(d) if d.year() == aujourdhui.year() => {
                format!("Vendu en {}", texte::nom_du_mois(*d))
            }
            Periode::Mois(d) => format!("Vendu en {} {}", texte::nom_du_mois(*d), d.year()),
        }
    }
}

// --- Graphique ---

pub(super) struct Barre {
    pub nom: String,
    pub montant: i64,
    /// Hauteur par rapport à la plus grande barre, de 0 à 1.
    part: f64,
    /// La période en cours, en vert foncé.
    pub actuelle: bool,
}

impl Barre {
    /// Hauteur en pixels, si la plus grande barre mesure `maximum`.
    pub fn hauteur(&self, maximum: &u32) -> u32 {
        ((self.part * f64::from(*maximum)).round() as u32).max(2)
    }

    pub fn valeur(&self) -> String {
        texte::argent(self.montant, "")
    }
}

/// Découpe les ventes : par heure pour un jour, par jour pour une semaine, par semaine pour un mois.
pub(super) fn barres(periode: &Periode, ventes: &[Vente], maintenant: NaiveDateTime) -> Vec<Barre> {
    let aujourdhui = maintenant.date();
    let mut barres: Vec<(String, i64, bool)> = Vec::new();
    match periode {
        Periode::Jour => {
            let heure = |v: &Vente| v.heure.get(..2).and_then(|h| h.parse::<u32>().ok()).unwrap_or(0);
            let fin = maintenant.hour();
            let debut = ventes.iter().map(heure).min().unwrap_or(fin).min(fin);
            // 8 barres au plus, pour que les nombres restent lisibles.
            let pas = (fin - debut) / 8 + 1;
            for h in (debut..=fin).step_by(pas as usize) {
                let tranche = h..h + pas;
                let montant = ventes.iter().filter(|v| tranche.contains(&heure(v))).map(|v| v.prix).sum();
                barres.push((format!("{h} h"), montant, tranche.contains(&fin)));
            }
        }
        Periode::Semaine => {
            for jour in periode.limites(aujourdhui).0.iter_days().take(7) {
                let date = jour.to_string();
                let montant = ventes.iter().filter(|v| v.date == date).map(|v| v.prix).sum();
                let actuelle = jour == aujourdhui;
                let nom = if actuelle { "auj.".into() } else { texte::jour_court(jour) };
                barres.push((nom, montant, actuelle));
            }
        }
        Periode::Mois(premier) => {
            let dernier = periode.limites(aujourdhui).1;
            for debut in [1, 8, 15, 22, 29] {
                let Some(du) = premier.with_day(debut).filter(|d| *d <= aujourdhui) else { break };
                let au = if debut == 29 { dernier } else { du + Days::new(6) };
                let (d, a) = (du.to_string(), au.to_string());
                let montant = ventes.iter().filter(|v| v.date >= d && v.date <= a).map(|v| v.prix).sum();
                let nom = if du == au { du.day().to_string() } else { format!("{} au {}", du.day(), au.day()) };
                barres.push((nom, montant, (du..=au).contains(&aujourdhui)));
            }
        }
    }
    let maximum = barres.iter().map(|b| b.1).max().unwrap_or(0).max(1) as f64;
    barres
        .into_iter()
        .map(|(nom, montant, actuelle)| Barre { nom, montant, part: montant.max(0) as f64 / maximum, actuelle })
        .collect()
}

/// Totaux par profil, le plus gros montant d'abord.
pub(super) fn par_profil(ventes: &[Vente]) -> Vec<Total> {
    let mut groupes: HashMap<&str, Total> = HashMap::new();
    for v in ventes {
        let total = groupes.entry(&v.profil).or_default();
        total.nombre += 1;
        total.montant += v.prix;
    }
    let mut totaux: Vec<Total> =
        groupes.into_iter().map(|(nom, t)| Total { nom: nom.into(), ..t }).collect();
    totaux.sort_by(|a, b| b.montant.cmp(&a.montant).then(a.nom.cmp(&b.nom)));
    totaux
}

// --- Page ---

struct LigneProfil {
    total: Total,
    /// Prix de la vente la plus récente.
    prix: i64,
    part: i64,
}

struct Onglet {
    cle: String,
    nom: String,
    actif: bool,
}

page!(PageVentes, "bureau/ventes.html", "mobile/ventes.html" {
    routeur: Routeur,
    onglets: Vec<Onglet>,
    /// Les mois plus anciens, dans une liste déroulante.
    anciens: Vec<Onglet>,
    cle: String,
    titre: String,
    total: Total,
    barres: Vec<Barre>,
    profils: Vec<LigneProfil>,
    ventes: Vec<Vente>,
    derniere: String,
    a_synchroniser: bool,
});

#[derive(Deserialize)]
pub struct Demande {
    #[serde(default)]
    periode: String,
}

pub async fn page(ctx: Contexte, Query(d): Query<Demande>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let periode = Periode::lire(&d.periode)?;
    let maintenant = Local::now().naive_local();
    let aujourdhui = maintenant.date();
    let base = &ctx.app.base;
    let (debut, fin) = periode.limites(aujourdhui);
    let ventes = base.ventes(routeur.id, &debut.to_string(), &fin.to_string())?;
    let montant: i64 = ventes.iter().map(|v| v.prix).sum();

    let onglet = |p: Periode, nom: String| Onglet { cle: p.cle(), actif: p == periode, nom };
    let ce_mois = aujourdhui.with_day(1).unwrap_or(aujourdhui);
    let anciens = base
        .totaux_par_mois(routeur.id)?
        .iter()
        .filter_map(|t| Periode::lire(&t.nom).ok())
        .filter_map(|p| match p {
            Periode::Mois(d) if d != ce_mois => {
                let nom = format!("{} {}", texte::majuscule(texte::nom_du_mois(d)), d.year());
                Some(onglet(p, nom))
            }
            _ => None,
        })
        .collect();
    let profils = par_profil(&ventes)
        .into_iter()
        .map(|total| LigneProfil {
            prix: ventes.iter().find(|v| v.profil == total.nom).map_or(0, |v| v.prix),
            part: (total.montant * 100 + montant / 2).checked_div(montant).unwrap_or(0),
            total,
        })
        .collect();
    afficher(PageVentes {
        cadre: ctx.cadre("Ventes", "ventes"),
        onglets: vec![
            onglet(Periode::Jour, "Aujourd’hui".into()),
            onglet(Periode::Semaine, "7 jours".into()),
            onglet(Periode::Mois(ce_mois), texte::majuscule(texte::nom_du_mois(ce_mois))),
        ],
        anciens,
        cle: periode.cle(),
        titre: periode.titre(aujourdhui),
        total: Total { nom: String::new(), nombre: ventes.len() as i64, montant },
        barres: barres(&periode, &ventes, maintenant),
        profils,
        ventes,
        derniere: base
            .derniere_synchro(routeur.id)?
            .map_or("jamais".into(), |d| d.format("%d/%m à %H:%M").to_string()),
        a_synchroniser: a_synchroniser(&ctx.app, routeur.id)?,
        routeur,
    })
}

pub async fn export(ctx: Contexte, Query(d): Query<Demande>) -> Page {
    let periode = Periode::lire(&d.periode)?;
    let (debut, fin) = periode.limites(Local::now().date_naive());
    let ventes = ctx.app.base.ventes(ctx.routeur()?.id, &debut.to_string(), &fin.to_string())?;
    // Le caractère du début aide LibreOffice et Excel à reconnaître les accents.
    let mut csv = String::from("\u{feff}date;heure;utilisateur;prix;ip;mac;validite;profil;commentaire\n");
    for v in &ventes {
        csv += &texte::ligne_csv(&[
            &v.date, &v.heure, &v.utilisateur, &v.prix.to_string(), &v.ip, &v.mac, &v.validite,
            &v.profil, &v.commentaire,
        ]);
    }
    let nom = match debut == fin {
        true => format!("ventes-{debut}.csv"),
        false => format!("ventes-{debut}-au-{fin}.csv"),
    };
    Ok(fichier_csv(&nom, csv))
}

pub(super) fn fichier_csv(nom: &str, contenu: String) -> Response {
    let entetes = [
        (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nom}\"")),
    ];
    (entetes, contenu).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vente(date: &str, heure: &str, prix: i64) -> Vente {
        Vente {
            date: date.into(), heure: heure.into(), utilisateur: "a".into(), prix, ip: String::new(),
            mac: String::new(), validite: String::new(), profil: "1h".into(), commentaire: String::new(),
        }
    }

    fn resume(b: &[Barre]) -> Vec<(&str, i64)> {
        b.iter().map(|b| (b.nom.as_str(), b.montant)).collect()
    }

    #[test]
    fn periodes() {
        assert_eq!(Periode::lire("").unwrap(), Periode::Semaine);
        assert_eq!(Periode::lire("2026-12").unwrap().cle(), "2026-12");
        for mauvaise in ["26", "2026/12", "abcd", "2026-13"] {
            assert!(Periode::lire(mauvaise).is_err());
        }
        let jour = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let fevrier = Periode::lire("2026-02").unwrap();
        assert_eq!(fevrier.limites(jour).1.to_string(), "2026-02-28");
        assert_eq!(fevrier.titre(jour), "Vendu en février");
    }

    #[test]
    fn decoupage_du_graphique() {
        let maintenant = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap().and_hms_opt(11, 5, 0).unwrap();
        let ventes = [vente("2026-12-30", "09:10:00", 100), vente("2026-12-30", "11:00:00", 200)];
        let jour = barres(&Periode::Jour, &ventes, maintenant);
        assert_eq!(resume(&jour), [("9 h", 100), ("10 h", 0), ("11 h", 200)]);
        assert_eq!(jour[0].hauteur(&200), 100);
        assert!(jour[2].actuelle);

        let semaine = barres(&Periode::Semaine, &ventes, maintenant);
        assert_eq!(semaine.len(), 7);
        assert_eq!((semaine[0].nom.as_str(), semaine[6].montant), ("jeu.", 300));

        let mois = barres(&Periode::lire("2026-12").unwrap(), &ventes, maintenant);
        assert_eq!(resume(&mois)[4], ("29 au 31", 300));
        // Un mois passé n'a pas de barre « en cours ».
        let novembre = barres(&Periode::lire("2026-11").unwrap(), &[], maintenant);
        assert!(novembre.iter().all(|b| !b.actuelle));
        assert_eq!(novembre.len(), 5);
    }
}
