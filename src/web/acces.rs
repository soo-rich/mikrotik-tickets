//! Mot de passe de l'application : première utilisation, connexion, changement.

use super::*;
use axum::Form;
use serde::Deserialize;

const LONGUEUR_MIN: usize = 8;
const ECHECS_MAX: u32 = 8;
const ATTENTE: Duration = Duration::from_secs(60);

#[derive(Template)]
#[template(path = "acces.html")]
struct PageAcces {
    installation: bool,
    erreur: Option<String>,
}

#[derive(Deserialize)]
pub struct Saisie {
    mot_de_passe: String,
    #[serde(default)]
    confirmation: String,
}

pub async fn installation(State(app): State<Arc<App>>) -> Page {
    if app.base.mot_de_passe_defini()? {
        return Ok(Redirect::to("/connexion").into_response());
    }
    afficher(PageAcces { installation: true, erreur: None })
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
            "Choisis d'abord le mot de passe depuis l'ordinateur.",
        ));
    }
    if let Err(erreur) = verifier_nouveau(&s) {
        return afficher(PageAcces { installation: true, erreur: Some(erreur) });
    }
    definir(&app, s.mot_de_passe).await?;
    Ok(avec_session(&app))
}

pub async fn connexion(State(app): State<Arc<App>>) -> Page {
    if !app.base.mot_de_passe_defini()? {
        return Ok(Redirect::to("/installation").into_response());
    }
    afficher(PageAcces { installation: false, erreur: None })
}

pub async fn connecter(State(app): State<Arc<App>>, Form(s): Form<Saisie>) -> Page {
    let refuser = |texte: &str| {
        afficher(PageAcces { installation: false, erreur: Some(texte.to_string()) })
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
        return refuser("Trop d'essais. Attends une minute.");
    }
    if !verifier(&app, s.mot_de_passe).await? {
        return refuser("Mot de passe incorrect.");
    }
    *app.echecs.lock().unwrap_or_else(|e| e.into_inner()) = (0, None);
    Ok(avec_session(&app))
}

pub async fn deconnexion(ctx: Contexte) -> Response {
    ctx.app.sessions().remove(&ctx.jeton);
    Redirect::to("/connexion").into_response()
}

#[derive(Deserialize)]
pub struct Changement {
    actuel: String,
    mot_de_passe: String,
    confirmation: String,
}

pub async fn changer_mot_de_passe(ctx: Contexte, Form(s): Form<Changement>) -> Page {
    if !verifier(&ctx.app, s.actuel).await? {
        return Ok(ctx.aller_erreur("/reglages", "Le mot de passe actuel est incorrect."));
    }
    let saisie = Saisie { mot_de_passe: s.mot_de_passe, confirmation: s.confirmation };
    if let Err(erreur) = verifier_nouveau(&saisie) {
        return Ok(ctx.aller_erreur("/reglages", erreur));
    }
    definir(&ctx.app, saisie.mot_de_passe).await?;
    // Les autres appareils doivent se reconnecter.
    ctx.app.sessions().retain(|jeton, _| *jeton == ctx.jeton);
    Ok(ctx.aller("/reglages", "Mot de passe changé."))
}

fn verifier_nouveau(s: &Saisie) -> Result<(), String> {
    if s.mot_de_passe.chars().count() < LONGUEUR_MIN {
        return Err(format!("Choisis au moins {LONGUEUR_MIN} caractères."));
    }
    if s.mot_de_passe != s.confirmation {
        return Err("Les deux mots de passe sont différents.".into());
    }
    Ok(())
}

// Le calcul de l'empreinte est lent exprès : on le fait hors du serveur web.

async fn verifier(app: &Arc<App>, mot_de_passe: String) -> Result<bool, ErreurWeb> {
    let app = app.clone();
    let travail = tokio::task::spawn_blocking(move || app.base.verifier_mot_de_passe(&mot_de_passe));
    Ok(travail.await.map_err(anyhow::Error::from)??)
}

async fn definir(app: &Arc<App>, mot_de_passe: String) -> Result<(), ErreurWeb> {
    let app = app.clone();
    let travail = tokio::task::spawn_blocking(move || app.base.definir_mot_de_passe(&mot_de_passe));
    Ok(travail.await.map_err(anyhow::Error::from)??)
}

fn avec_session(app: &App) -> Response {
    let cookie = format!(
        "{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
        app.ouvrir_session(),
        DUREE_SESSION.as_secs()
    );
    ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
}
