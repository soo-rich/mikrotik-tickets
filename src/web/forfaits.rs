//! Forfaits : les profils du hotspot, avec leur prix et leur validité.

use super::*;
use crate::{
    hotspot::{self, Moniteur, Profil},
    routeros::Client,
    scripts::{Forfait, Mode},
};
use axum::Form;
use serde::Deserialize;

/// Script `on-login` d'un profil : la copie locale, sinon le routeur (environ 30 s).
pub(super) async fn script_connu(
    app: &App,
    routeur: i64,
    profil_id: &str,
    c: &mut Client,
) -> Result<String, ErreurWeb> {
    if let Some(script) = app.base.scripts(routeur)?.remove(profil_id) {
        return Ok(script);
    }
    let script = hotspot::lire_script(c, profil_id).await?;
    app.base.retenir_script(routeur, profil_id, &script)?;
    Ok(script)
}

struct LigneForfait {
    profil: Profil,
    /// `None` si le script n'a pas encore été lu sur le routeur.
    script_lu: bool,
    forfait: Option<Forfait>,
    temps: String,
}

#[derive(Template)]
#[template(path = "forfaits.html")]
struct PageForfaits {
    cadre: Cadre,
    routeur: Routeur,
    lignes: Vec<LigneForfait>,
    moniteur: Moniteur,
}

pub async fn liste(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let profils = hotspot::profils(&mut c).await?;
    let moniteur = hotspot::moniteur(&mut c).await?;
    let scripts = ctx.app.base.scripts(routeur.id)?;
    let mut temps = ctx.app.base.temps(routeur.id)?;
    let lignes = profils
        .into_iter()
        .map(|p| LigneForfait {
            script_lu: scripts.contains_key(&p.id),
            forfait: scripts.get(&p.id).and_then(|s| Forfait::depuis_script(s)),
            temps: temps.remove(&p.nom).unwrap_or_default(),
            profil: p,
        })
        .collect();
    afficher(PageForfaits { cadre: ctx.cadre("Forfaits", "forfaits")?, routeur, lignes, moniteur })
}

pub async fn installer_moniteur(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?;
    let mut c = hotspot::connecter(routeur).await?;
    hotspot::installer_moniteur(&mut c).await?;
    Ok(ctx.aller(&format!("/r/{}/forfaits", routeur.id), "Contrôle des expirations actif."))
}

#[derive(Template)]
#[template(path = "forfait.html")]
struct PageForfait {
    cadre: Cadre,
    routeur: Routeur,
    p: Profil,
    f: Forfait,
    temps: String,
    /// Le script du routeur n'a pas été écrit par Mikhmon.
    script_etranger: bool,
    pools: Vec<String>,
    files: Vec<String>,
    modes: [(Mode, &'static str); 5],
}

const MODES: [(Mode, &str); 5] = [
    (Mode::BloquerEtVendre, "Expire, vente enregistrée"),
    (Mode::Bloquer, "Expire, sans enregistrer la vente"),
    (Mode::SupprimerEtVendre, "Expire (marque X), vente enregistrée"),
    (Mode::Supprimer, "Expire (marque X), sans enregistrer la vente"),
    (Mode::Aucun, "N'expire jamais"),
];

pub async fn nouveau(ctx: Contexte) -> Page {
    let p = Profil { partages: "1".into(), ..Default::default() };
    let f = Forfait { mode: Mode::BloquerEtVendre, validite: "1d".into(), ..Default::default() };
    page_forfait(ctx, p, f, false).await
}

pub async fn fiche(ctx: Contexte, Path((_, id)): Path<(i64, String)>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let p = trouver(&mut c, &id).await?;
    let script = script_connu(&ctx.app, routeur.id, &id, &mut c).await?;
    let f = Forfait::depuis_script(&script);
    let script_etranger = f.is_none() && !script.is_empty();
    page_forfait(ctx, p, f.unwrap_or_default(), script_etranger).await
}

async fn trouver(c: &mut Client, id: &str) -> Result<Profil, ErreurWeb> {
    let profil = hotspot::profils(c).await?.into_iter().find(|p| p.id == id);
    profil.ok_or_else(|| ErreurWeb::introuvable("Ce forfait n'existe plus."))
}

async fn page_forfait(ctx: Contexte, p: Profil, f: Forfait, script_etranger: bool) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let titre = if p.id.is_empty() { "Nouveau forfait" } else { "Modifier le forfait" };
    afficher(PageForfait {
        cadre: ctx.cadre(titre, "forfaits")?,
        temps: ctx.app.base.temps(routeur.id)?.remove(&p.nom).unwrap_or_default(),
        pools: hotspot::noms(&mut c, "/ip/pool").await?,
        files: hotspot::noms(&mut c, "/queue/simple").await?,
        modes: MODES,
        routeur,
        p,
        f,
        script_etranger,
    })
}

#[derive(Deserialize)]
pub struct Saisie {
    /// Identifiant du profil modifié, vide pour un nouveau.
    id: String,
    nom: String,
    debit: String,
    partages: String,
    pool: String,
    file: String,
    mode: String,
    validite: String,
    prix: String,
    prix_vente: String,
    temps: String,
    verrou_mac: Option<String>,
    verrou_serveur: Option<String>,
    remplacer_script: Option<String>,
}

pub async fn enregistrer(ctx: Contexte, Form(s): Form<Saisie>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let prix = |texte: &str| match texte.trim() {
        "" => Ok(0),
        t => t.parse::<u64>().map_err(|_| ErreurWeb::saisie("Prix invalide : écris un nombre entier.")),
    };
    let forfait = Forfait {
        mode: Mode::depuis_code(&s.mode),
        prix: prix(&s.prix)?,
        validite: lire_duree(&s.validite, "Validité")?,
        prix_vente: prix(&s.prix_vente)?,
        verrou_mac: s.verrou_mac.is_some(),
        verrou_serveur: s.verrou_serveur.is_some(),
    };
    let temps = lire_duree(&s.temps, "Temps de connexion")?;
    let profil = Profil {
        id: s.id,
        nom: s.nom.split_whitespace().collect::<Vec<_>>().join("-"),
        par_defaut: false,
        pool: s.pool,
        partages: match s.partages.trim() {
            "unlimited" => "unlimited".into(),
            t => t.parse::<u32>().ok().filter(|n| *n > 0).map(|n| n.to_string()).ok_or_else(
                || ErreurWeb::saisie("Appareils par ticket : écris un nombre, ou unlimited."),
            )?,
        },
        debit: s.debit.trim().to_string(),
        file_parente: s.file,
    };
    // Le nom est écrit dans un script du routeur : seuls des caractères sûrs sont acceptés.
    let sur = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    if profil.nom.is_empty() || !profil.nom.chars().all(sur) {
        return Err(ErreurWeb::saisie("Nom : lettres sans accent, chiffres, tiret ou point."));
    }

    let mut c = hotspot::connecter(&routeur).await?;
    let (ancien_nom, ancien_script) = if profil.id.is_empty() {
        (String::new(), String::new())
    } else {
        let nom = trouver(&mut c, &profil.id).await?.nom;
        (nom, script_connu(&ctx.app, routeur.id, &profil.id, &mut c).await?)
    };
    let script = choisir_script(
        &ancien_nom,
        &ancien_script,
        &profil.nom,
        &forfait,
        s.remplacer_script.is_some(),
    )
    .map_err(ErreurWeb::saisie)?;

    let app = ctx.app.clone();
    let (id, nom) = (routeur.id, profil.nom.clone());
    jusqu_au_bout(async move {
        let profil_id = hotspot::enregistrer_profil(&mut c, &profil, script.as_deref()).await?;
        if let Some(script) = script.as_deref().or(profil.id.is_empty().then_some("")) {
            app.base.retenir_script(id, &profil_id, script)?;
        }
        if ancien_nom != profil.nom {
            app.base.definir_temps(id, &ancien_nom, "")?;
        }
        app.base.definir_temps(id, &profil.nom, &temps)?;
        Ok::<_, ErreurWeb>(())
    })
    .await??;
    Ok(ctx.aller(&format!("/r/{id}/forfaits"), format!("Forfait « {nom} » enregistré.")))
}

/// Décide du script à envoyer. `None` : laisser celui du routeur intact.
fn choisir_script(
    ancien_nom: &str,
    ancien_script: &str,
    nom: &str,
    forfait: &Forfait,
    remplacer: bool,
) -> Result<Option<String>, String> {
    let ancien = Forfait::depuis_script(ancien_script);
    let etranger = ancien.is_none() && !ancien_script.is_empty();
    let sans_script = ancien_script.is_empty() && *forfait == Forfait::default();
    let inchange = ancien.as_ref() == Some(forfait) && ancien_nom == nom;
    if (etranger && !remplacer) || sans_script || inchange {
        return Ok(None);
    }
    forfait.script(nom).map(Some)
}

/// Oublie la copie locale et relit le script sur le routeur.
pub async fn relire(ctx: Contexte, Path((_, id)): Path<(i64, String)>) -> Page {
    let routeur = ctx.routeur()?;
    ctx.app.base.oublier_script(routeur.id, &id)?;
    Ok(ctx.aller(&format!("/r/{}/forfaits/{id}", routeur.id), "Forfait relu sur le routeur."))
}

pub async fn supprimer(ctx: Contexte, Path((_, id)): Path<(i64, String)>) -> Page {
    let routeur = ctx.routeur()?;
    let adresse = format!("/r/{}/forfaits", routeur.id);
    let mut c = hotspot::connecter(routeur).await?;
    let profil = trouver(&mut c, &id).await?;
    let comptes = hotspot::utilisateurs(&mut c, Some(&profil.nom)).await?.len();
    if comptes > 0 {
        return Ok(ctx.aller_erreur(
            &adresse,
            format!("« {} » a encore {comptes} compte(s) : il n'a pas été supprimé.", profil.nom),
        ));
    }
    hotspot::supprimer_profil(&mut c, &id).await?;
    ctx.app.base.oublier_script(routeur.id, &id)?;
    ctx.app.base.definir_temps(routeur.id, &profil.nom, "")?;
    Ok(ctx.aller(&adresse, format!("Forfait « {} » supprimé.", profil.nom)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ne_remplace_le_script_que_si_necessaire() {
        let f = Forfait { mode: Mode::Bloquer, prix: 100, validite: "1d".into(), ..Default::default() };
        let script = f.script("24h").unwrap();
        let plus_cher = Forfait { prix: 200, ..f.clone() };

        assert_eq!(choisir_script("24h", &script, "24h", &f, false), Ok(None));
        assert!(choisir_script("24h", &script, "24h", &plus_cher, false).unwrap().is_some());
        assert!(choisir_script("24h", &script, "jour", &f, false).unwrap().is_some());
        // Un script écrit à la main n'est remplacé que sur demande.
        assert_eq!(choisir_script("24h", ":log info x", "24h", &f, false), Ok(None));
        assert!(choisir_script("24h", ":log info x", "24h", &f, true).unwrap().is_some());
        assert_eq!(choisir_script("", "", "libre", &Forfait::default(), false), Ok(None));
    }
}
