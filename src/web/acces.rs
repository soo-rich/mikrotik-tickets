//! Connexion à l'application, et choix du mot de passe à la première utilisation.

use super::*;
use axum::{Form, extract::Query};
use serde::Deserialize;

const LONGUEUR_MIN: usize = 8;
const ECHECS_MAX: u32 = 8;
const ATTENTE: Duration = Duration::from_secs(60);
const DUREE_AUTORISATION: Duration = Duration::from_secs(5 * 60);

/// Autorisation de remplacer un mot de passe oublié. Seule l'appli Android en crée une, après
/// avoir vérifié l'empreinte ou le code du téléphone : sur PC, elle reste toujours vide.
static AUTORISATION: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// Crée le jeton à donner à `/nouveau-mot-de-passe`. Il remplace le précédent.
pub fn autoriser_nouveau_mot_de_passe() -> String {
    let jeton = nouveau_jeton();
    *AUTORISATION.lock().unwrap_or_else(|e| e.into_inner()) = Some((jeton.clone(), Instant::now()));
    jeton
}

fn autorise(jeton: &str) -> bool {
    correspond(&AUTORISATION.lock().unwrap_or_else(|e| e.into_inner()), jeton)
}

fn correspond(autorisation: &Option<(String, Instant)>, jeton: &str) -> bool {
    autorisation.as_ref().is_some_and(|(j, debut)| j == jeton && debut.elapsed() < DUREE_AUTORISATION)
}

/// Le jeton ne sert qu'une fois : deux envois simultanés ne peuvent pas réussir tous les deux.
fn utiliser_autorisation(jeton: &str) -> bool {
    let mut autorisation = AUTORISATION.lock().unwrap_or_else(|e| e.into_inner());
    let valable = correspond(&autorisation, jeton);
    if valable {
        *autorisation = None;
    }
    valable
}

#[derive(Template)]
#[template(path = "commun/acces.html")]
struct PageAcces {
    installation: bool,
    /// Vide, sauf pour remplacer un mot de passe oublié.
    jeton: String,
    utilisateur: String,
    erreur: Option<String>,
}

impl DeuxDessins for PageAcces {
    fn html(self) -> askama::Result<String> {
        self.render()
    }
}

#[derive(Deserialize)]
pub struct Saisie {
    utilisateur: String,
    mot_de_passe: String,
    #[serde(default)]
    confirmation: String,
    #[serde(default)]
    jeton: String,
}

#[derive(Deserialize)]
pub struct Autorisation {
    #[serde(default)]
    jeton: String,
}

pub async fn installation(State(app): State<Arc<App>>) -> Page {
    if app.base.mot_de_passe_defini()? {
        return Ok(Redirect::to("/connexion").into_response());
    }
    afficher(PageAcces { installation: true, jeton: String::new(), utilisateur: "admin".into(), erreur: None })
}

pub async fn installer(
    State(app): State<Arc<App>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    Form(s): Form<Saisie>,
) -> Page {
    if app.base.mot_de_passe_defini()? {
        return Ok(Redirect::to("/connexion").into_response());
    }
    if !client.ip().to_canonical().is_loopback() {
        return Err(ErreurWeb::new(
            StatusCode::FORBIDDEN,
            "Choisissez d'abord le mot de passe depuis l'ordinateur.",
        ));
    }
    let utilisateur = s.utilisateur.trim().to_string();
    if let Err(erreur) = verifier_compte(&utilisateur, &s) {
        return afficher(PageAcces { installation: true, jeton: String::new(), utilisateur, erreur: Some(erreur) });
    }
    app.base.definir_preferences(&Preferences { utilisateur, ..app.base.preferences()? })?;
    definir(&app, s.mot_de_passe).await?;
    avec_session(&app)
}

/// Page ouverte par l'appli Android, une fois le propriétaire du téléphone reconnu.
pub async fn oubli(State(app): State<Arc<App>>, Query(a): Query<Autorisation>) -> Page {
    if !autorise(&a.jeton) {
        return Err(autorisation_refusee());
    }
    let utilisateur = app.base.preferences()?.utilisateur;
    afficher(PageAcces { installation: false, jeton: a.jeton, utilisateur, erreur: None })
}

pub async fn remplacer(State(app): State<Arc<App>>, Form(s): Form<Saisie>) -> Page {
    if !autorise(&s.jeton) {
        return Err(autorisation_refusee());
    }
    let utilisateur = s.utilisateur.trim().to_string();
    if let Err(erreur) = verifier_compte(&utilisateur, &s) {
        return afficher(PageAcces { installation: false, jeton: s.jeton, utilisateur, erreur: Some(erreur) });
    }
    if !utiliser_autorisation(&s.jeton) {
        return Err(autorisation_refusee());
    }
    app.base.definir_preferences(&Preferences { utilisateur, ..app.base.preferences()? })?;
    definir(&app, s.mot_de_passe).await?;
    // Les appareils connectés avec l'ancien mot de passe doivent se reconnecter.
    app.sessions().clear();
    *app.echecs.lock().unwrap_or_else(|e| e.into_inner()) = (0, None);
    avec_session(&app)
}

fn autorisation_refusee() -> ErreurWeb {
    ErreurWeb::new(
        StatusCode::FORBIDDEN,
        "Cette demande n'est plus valable. Touchez à nouveau « Mot de passe oublié ».",
    )
}

pub async fn connexion(State(app): State<Arc<App>>) -> Page {
    if !app.base.mot_de_passe_defini()? {
        return Ok(Redirect::to("/installation").into_response());
    }
    afficher(PageAcces { installation: false, jeton: String::new(), utilisateur: String::new(), erreur: None })
}

pub async fn connecter(State(app): State<Arc<App>>, Form(s): Form<Saisie>) -> Page {
    let saisi = s.utilisateur.trim().to_string();
    let refuser = |texte: &str| {
        let erreur = Some(texte.to_string());
        afficher(PageAcces { installation: false, jeton: String::new(), utilisateur: saisi.clone(), erreur })
    };
    // Compté avant la vérification, pour que des essais simultanés comptent aussi.
    let bloque = {
        let mut echecs = app.echecs.lock().unwrap_or_else(|e| e.into_inner());
        if echecs.1.is_some_and(|dernier| dernier.elapsed() > ATTENTE) {
            *echecs = (0, None);
        }
        let bloque = echecs.0 >= ECHECS_MAX;
        if !bloque {
            *echecs = (echecs.0 + 1, Some(Instant::now()));
        }
        bloque
    };
    if bloque {
        return refuser("Trop d'essais. Attendez une minute.");
    }
    // Le mot de passe est toujours vérifié : la durée ne dit pas si le nom existe.
    let nom_juste = saisi.to_lowercase() == app.base.preferences()?.utilisateur.to_lowercase();
    if !verifier(&app, s.mot_de_passe).await? || !nom_juste {
        return refuser("Nom d'utilisateur ou mot de passe incorrect.");
    }
    *app.echecs.lock().unwrap_or_else(|e| e.into_inner()) = (0, None);
    avec_session(&app)
}

pub async fn deconnexion(ctx: Contexte) -> Response {
    ctx.app.sessions().remove(&ctx.jeton);
    Redirect::to("/connexion").into_response()
}

fn verifier_compte(utilisateur: &str, s: &Saisie) -> Result<(), String> {
    if utilisateur.is_empty() {
        return Err("Donnez un nom d'utilisateur.".into());
    }
    verifier_nouveau(&s.mot_de_passe, &s.confirmation)
}

pub(super) fn verifier_nouveau(mot_de_passe: &str, confirmation: &str) -> Result<(), String> {
    if mot_de_passe.chars().count() < LONGUEUR_MIN {
        return Err(format!("Choisissez un mot de passe d'au moins {LONGUEUR_MIN} caractères."));
    }
    if mot_de_passe != confirmation {
        return Err("Les deux mots de passe sont différents.".into());
    }
    Ok(())
}

// Le calcul de l'empreinte est lent exprès : on le fait hors du serveur web.

pub(super) async fn verifier(app: &Arc<App>, mot_de_passe: String) -> Result<bool, ErreurWeb> {
    let app = app.clone();
    let travail = tokio::task::spawn_blocking(move || app.base.verifier_mot_de_passe(&mot_de_passe));
    Ok(travail.await.map_err(anyhow::Error::from)??)
}

pub(super) async fn definir(app: &Arc<App>, mot_de_passe: String) -> Result<(), ErreurWeb> {
    let app = app.clone();
    let travail = tokio::task::spawn_blocking(move || app.base.definir_mot_de_passe(&mot_de_passe));
    Ok(travail.await.map_err(anyhow::Error::from)??)
}

fn avec_session(app: &App) -> Page {
    let cookie = format!(
        "{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
        app.ouvrir_session(app.base.preferences()?.deconnexion),
        DUREE_COOKIE.as_secs()
    );
    Ok(([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autorisation_a_usage_unique() {
        assert!(!autorise("") && !utiliser_autorisation(""));
        let ancien = autoriser_nouveau_mot_de_passe();
        let jeton = autoriser_nouveau_mot_de_passe();
        assert!(!autorise(&ancien) && !autorise("") && autorise(&jeton));
        assert!(utiliser_autorisation(&jeton));
        assert!(!autorise(&jeton) && !utiliser_autorisation(&jeton));
    }

    #[test]
    fn autorisation_perimee() {
        let Some(debut) = Instant::now().checked_sub(DUREE_AUTORISATION) else { return };
        assert!(!correspond(&Some(("a".into(), debut)), "a"));
        assert!(correspond(&Some(("a".into(), Instant::now())), "a"));
    }
}
