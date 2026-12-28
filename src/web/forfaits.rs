//! Profils (ou forfaits) : ceux du hotspot, avec leur prix et leur validité.

use super::*;
use crate::{
    hotspot::{self, Etat, Moniteur, Profil, Utilisateur},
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

/// Un profil du routeur, complété par ce que l'application sait de lui.
pub(super) struct LigneProfil {
    pub profil: Profil,
    /// Faux si le script n'a pas encore été lu sur le routeur : prix et validité inconnus.
    pub lu: bool,
    pub forfait: Option<Forfait>,
    pub stock: usize,
}

impl LigneProfil {
    /// Prix à afficher, `None` s'il est inconnu.
    pub fn prix(&self) -> Option<i64> {
        self.forfait.as_ref().map(Forfait::prix_affiche)
    }

    pub fn validite(&self) -> String {
        match &self.forfait {
            Some(f) if !f.validite.is_empty() => crate::duree::en_francais(&f.validite),
            Some(_) => "Illimitée".into(),
            None if self.lu => "Script personnel".into(),
            None => "À lire".into(),
        }
    }

    pub fn debit(&self) -> String {
        match self.profil.debit.as_str() {
            "" => "Illimité".into(),
            d => debit(d),
        }
    }

    pub fn partage(&self) -> String {
        match self.profil.partages.parse::<u64>() {
            Ok(n) => nb(n, "appareil"),
            Err(_) => "Illimité".into(),
        }
    }
}

/// Nombre de tickets jamais utilisés, par profil.
pub(super) fn stocks(comptes: &[Utilisateur]) -> HashMap<String, usize> {
    let mut stocks = HashMap::new();
    for u in comptes.iter().filter(|u| u.etat() == Etat::Neuf && !u.systeme()) {
        *stocks.entry(u.profil.clone()).or_default() += 1;
    }
    stocks
}

/// Profils utilisables pour des tickets, sans attendre les scripts encore inconnus.
pub(super) async fn lignes(
    app: &App,
    routeur: i64,
    c: &mut Client,
    comptes: &[Utilisateur],
) -> Result<Vec<LigneProfil>, ErreurWeb> {
    let scripts = app.base.scripts(routeur)?;
    let mut stocks = stocks(comptes);
    Ok(hotspot::profils(c)
        .await?
        .into_iter()
        .map(|p| LigneProfil {
            lu: scripts.contains_key(&p.id),
            forfait: scripts.get(&p.id).and_then(|s| Forfait::depuis_script(s)),
            stock: stocks.remove(&p.nom).unwrap_or(0),
            profil: p,
        })
        .collect())
}

page!(PageProfils, "bureau/profils.html", "mobile/profils.html" {
    routeur: Routeur,
    lignes: Vec<LigneProfil>,
    moniteur: Moniteur,
    formulaire: Option<Formulaire>,
});

/// Formulaire ouvert par-dessus la liste.
struct Formulaire {
    p: Profil,
    f: Forfait,
    temps: String,
    /// Le script du routeur n'a pas été écrit par Mikhmon.
    script_etranger: bool,
    pools: Vec<String>,
    files: Vec<String>,
}

impl Formulaire {
    fn modes(&self) -> [(Mode, &'static str); 5] {
        MODES
    }
}

pub async fn liste(ctx: Contexte) -> Page {
    let c = hotspot::connecter(ctx.routeur()?).await?;
    page_profils(ctx, c, None).await
}

async fn page_profils(
    ctx: Contexte,
    mut c: Client,
    ouvert: Option<(Profil, Forfait, bool)>,
) -> Page {
    let routeur = ctx.routeur()?.clone();
    let comptes = hotspot::utilisateurs(&mut c, None).await?;
    let formulaire = match ouvert {
        None => None,
        Some((p, f, script_etranger)) => Some(Formulaire {
            temps: ctx.app.base.temps(routeur.id)?.remove(&p.nom).unwrap_or_default(),
            pools: hotspot::noms(&mut c, "/ip/pool").await?,
            files: hotspot::noms(&mut c, "/queue/simple").await?,
            p,
            f,
            script_etranger,
        }),
    };
    afficher(PageProfils {
        cadre: ctx.cadre("Profils", "profils"),
        lignes: lignes(&ctx.app, routeur.id, &mut c, &comptes).await?,
        moniteur: hotspot::moniteur(&mut c).await?,
        routeur,
        formulaire,
    })
}

pub async fn installer_moniteur(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?;
    let mut c = hotspot::connecter(routeur).await?;
    hotspot::installer_moniteur(&mut c).await?;
    Ok(ctx.aller(&format!("/r/{}/profils", routeur.id), "Contrôle des expirations activé."))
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
    let c = hotspot::connecter(ctx.routeur()?).await?;
    page_profils(ctx, c, Some((p, f, false))).await
}

pub async fn fiche(ctx: Contexte, Path((_, id)): Path<(i64, String)>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let p = trouver(&mut c, &id).await?;
    let script = script_connu(&ctx.app, routeur.id, &id, &mut c).await?;
    let f = Forfait::depuis_script(&script);
    let script_etranger = f.is_none() && !script.is_empty();
    page_profils(ctx, c, Some((p, f.unwrap_or_default(), script_etranger))).await
}

async fn trouver(c: &mut Client, id: &str) -> Result<Profil, ErreurWeb> {
    let profil = hotspot::profils(c).await?.into_iter().find(|p| p.id == id);
    profil.ok_or_else(|| ErreurWeb::introuvable("Ce profil n'existe plus."))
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
        t => t.replace([' ', '\u{a0}'], "").parse::<u64>().map_err(|_| ErreurWeb::saisie("Prix invalide : écrivez un nombre entier.")),
    };
    let forfait = Forfait {
        mode: Mode::depuis_code(&s.mode),
        prix: prix(&s.prix)?,
        validite: texte::lire_duree(&s.validite, "Validité")?,
        prix_vente: prix(&s.prix_vente)?,
        verrou_mac: s.verrou_mac.is_some(),
        verrou_serveur: s.verrou_serveur.is_some(),
    };
    let temps = texte::lire_duree(&s.temps, "Temps de connexion")?;
    let mut profil = Profil {
        id: s.id,
        nom: s.nom.split_whitespace().collect::<Vec<_>>().join("-"),
        par_defaut: false,
        pool: s.pool,
        partages: match s.partages.trim() {
            "unlimited" => "unlimited".into(),
            t => t.parse::<u32>().ok().filter(|n| *n > 0).map(|n| n.to_string()).ok_or_else(
                || ErreurWeb::saisie("Appareils par ticket : écrivez un nombre, ou unlimited."),
            )?,
        },
        debit: texte::lire_debit(&s.debit)?,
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
        let ancien = trouver(&mut c, &profil.id).await?;
        // "2M" et "2M/2M" s'affichent pareil : sans changement, on garde l'écriture du routeur.
        if debit(&ancien.debit) == debit(&profil.debit) {
            profil.debit = ancien.debit;
        }
        (ancien.nom, script_connu(&ctx.app, routeur.id, &profil.id, &mut c).await?)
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
    ctx.noter(format!("Profil « {nom} » enregistré"));
    Ok(ctx.aller(&format!("/r/{id}/profils"), format!("Profil « {nom} » enregistré.")))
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
    Ok(ctx.aller(&format!("/r/{}/profils/{id}", routeur.id), "Profil relu sur le routeur."))
}

pub async fn supprimer(ctx: Contexte, Path((_, id)): Path<(i64, String)>) -> Page {
    let routeur = ctx.routeur()?;
    let adresse = format!("/r/{}/profils", routeur.id);
    let mut c = hotspot::connecter(routeur).await?;
    let profil = trouver(&mut c, &id).await?;
    let comptes = hotspot::utilisateurs(&mut c, Some(&profil.nom)).await?.len();
    if comptes > 0 {
        return Ok(ctx.aller_erreur(
            &adresse,
            format!("« {} » a encore {} : il n'a pas été supprimé.", profil.nom, nb(comptes, "ticket")),
        ));
    }
    hotspot::supprimer_profil(&mut c, &id).await?;
    ctx.app.base.oublier_script(routeur.id, &id)?;
    ctx.app.base.definir_temps(routeur.id, &profil.nom, "")?;
    ctx.noter(format!("Profil « {} » supprimé", profil.nom));
    Ok(ctx.aller(&adresse, format!("Profil « {} » supprimé.", profil.nom)))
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
