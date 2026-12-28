//! Rapports de ventes, à partir de la copie locale mise à jour depuis le routeur.

use super::*;
use crate::{
    base::{Total, Vente},
    duree, hotspot,
};
use axum::extract::Query;
use chrono::{Datelike, Local};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Vrai si la dernière mise à jour date de plus de 10 minutes.
pub(super) fn a_synchroniser(app: &App, routeur: i64) -> Result<bool, ErreurWeb> {
    let derniere = app.base.derniere_synchro(routeur)?;
    Ok(derniere.is_none_or(|d| (Local::now() - d).num_minutes().abs() >= 10))
}

/// Copie les nouvelles ventes du routeur dans la base. Renvoie le nombre d'ajouts.
async fn synchroniser(app: &App, routeur: &Routeur) -> Result<usize, ErreurWeb> {
    let mut mois = Vec::new();
    // La première fois, on lit tout. Ensuite, seulement les mois depuis la dernière lecture.
    if let Some(derniere) = app.base.derniere_synchro(routeur.id)? {
        let mut jour = (derniere - chrono::Duration::days(1)).date_naive();
        let fin = Local::now().date_naive();
        while (jour.year(), jour.month()) <= (fin.year(), fin.month()) {
            mois.push(duree::proprietaire_du_mois(jour.year(), jour.month()));
            jour = jour + chrono::Months::new(1);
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
    Ok(ctx.aller(&format!("/r/{id}/ventes"), format!("{ajouts} nouvelle(s) vente(s).")))
}

#[derive(Deserialize)]
pub struct Periode {
    /// "2026", "2026-12" ou "2026-12-25". Vide : le mois en cours.
    #[serde(default)]
    periode: String,
}

impl Periode {
    fn lire(self) -> Result<String, ErreurWeb> {
        if self.periode.is_empty() {
            return Ok(Local::now().format("%Y-%m").to_string());
        }
        let modele = "0000-00-00";
        let valide = [4, 7, 10].contains(&self.periode.len())
            && self.periode.chars().zip(modele.chars()).all(|(c, m)| {
                if m == '-' { c == '-' } else { c.is_ascii_digit() }
            });
        if !valide {
            return Err(ErreurWeb::saisie("Période invalide."));
        }
        Ok(self.periode)
    }
}

#[derive(Template)]
#[template(path = "ventes.html")]
struct PageVentes {
    cadre: Cadre,
    routeur: Routeur,
    periode: String,
    total: Total,
    par_jour: Vec<Total>,
    par_forfait: Vec<Total>,
    par_mois: Vec<Total>,
    ventes: Vec<Vente>,
    derniere: String,
    a_synchroniser: bool,
}

pub async fn page(ctx: Contexte, Query(p): Query<Periode>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let periode = p.lire()?;
    let base = &ctx.app.base;
    let ventes = base.ventes(routeur.id, &periode)?;
    let mut par_jour = regrouper(&ventes, |v| &v.date);
    par_jour.reverse();
    let mut par_forfait = regrouper(&ventes, |v| &v.profil);
    par_forfait.sort_by_key(|t| std::cmp::Reverse(t.montant));
    afficher(PageVentes {
        cadre: ctx.cadre("Ventes", "ventes")?,
        total: base.total(routeur.id, &periode)?,
        par_mois: base.totaux_par_mois(routeur.id)?,
        derniere: base
            .derniere_synchro(routeur.id)?
            .map_or("jamais".into(), |d| d.format("%d/%m/%Y à %H:%M").to_string()),
        a_synchroniser: a_synchroniser(&ctx.app, routeur.id)?,
        routeur,
        periode,
        par_jour,
        par_forfait,
        ventes,
    })
}

/// Totaux par clé (jour ou forfait), dans l'ordre alphabétique des clés.
fn regrouper(ventes: &[Vente], cle: impl Fn(&Vente) -> &String) -> Vec<Total> {
    let mut groupes: BTreeMap<&String, Total> = BTreeMap::new();
    for v in ventes {
        let total = groupes.entry(cle(v)).or_default();
        total.nombre += 1;
        total.montant += v.prix;
    }
    groupes.into_iter().map(|(nom, t)| Total { nom: nom.clone(), ..t }).collect()
}

pub async fn export(ctx: Contexte, Query(p): Query<Periode>) -> Page {
    let periode = p.lire()?;
    let ventes = ctx.app.base.ventes(ctx.routeur()?.id, &periode)?;
    // Le caractère du début aide LibreOffice et Excel à reconnaître les accents.
    let mut csv = String::from("\u{feff}date;heure;utilisateur;prix;ip;mac;validite;profil;commentaire\n");
    for v in &ventes {
        let prix = v.prix.to_string();
        let champs = [
            &v.date, &v.heure, &v.utilisateur, &prix, &v.ip, &v.mac, &v.validite, &v.profil,
            &v.commentaire,
        ];
        csv += &champs.map(|c| champ_csv(c)).join(";");
        csv.push('\n');
    }
    let nom = format!("attachment; filename=\"ventes-{periode}.csv\"");
    let entetes =
        [(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, nom)];
    Ok((entetes, csv).into_response())
}

/// Protège un champ pour un tableur.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periodes() {
        for bonne in ["2026", "2026-12", "2026-12-25"] {
            assert!(Periode { periode: bonne.into() }.lire().is_ok());
        }
        for mauvaise in ["26", "2026-1", "2026/12", "abcd"] {
            assert!(Periode { periode: mauvaise.into() }.lire().is_err());
        }
    }

    #[test]
    fn csv_protege() {
        assert_eq!(champ_csv("a;b"), "\"a;b\"");
        assert_eq!(champ_csv("=1+1"), "'=1+1");
        assert_eq!(champ_csv("abc"), "abc");
    }
}
