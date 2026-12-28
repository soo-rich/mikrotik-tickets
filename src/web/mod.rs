//! Interface web : routes, sessions et protections.

mod acces;
mod accueil;
mod comptes;
mod connectes;
mod forfaits;
mod impression;
mod journal;
mod parametres;
mod routeurs;
mod texte;
mod tickets;
mod ventes;

pub use acces::autoriser_nouveau_mot_de_passe;
pub use texte::{debit, nb, octets};

use crate::{
    base::{Base, Routeur},
    preferences::Preferences,
    routeros,
};
use askama::Template;
use axum::{
    Router,
    extract::{ConnectInfo, FromRequestParts, Path, Request, State},
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use std::{
    collections::HashMap,
    future::Future,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Durée du cookie. La vraie limite est `Preferences::deconnexion`, contrôlée par le serveur.
const DUREE_COOKIE: Duration = Duration::from_secs(30 * 24 * 3600);
const COOKIE: &str = "tickets_session";

/// État partagé par toutes les pages.
pub struct App {
    pub base: Base,
    pub port: u16,
    sessions: Mutex<HashMap<String, Session>>,
    echecs: Mutex<(u32, Option<Instant>)>,
}

struct Session {
    /// `None` : pas de déconnexion automatique.
    fin: Option<Instant>,
    /// Message affiché une seule fois sur la page suivante.
    message: Option<Message>,
}

#[derive(Clone)]
pub struct Message {
    pub erreur: bool,
    pub texte: String,
}

impl Session {
    fn valide(&self) -> bool {
        self.fin.is_none_or(|fin| fin > Instant::now())
    }

    /// Repousse la déconnexion automatique.
    fn prolonger(&mut self, minutes: u64) {
        self.fin = (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes * 60));
    }
}

impl App {
    pub fn new(base: Base, port: u16) -> Arc<App> {
        Arc::new(App {
            base,
            port,
            sessions: Mutex::default(),
            echecs: Mutex::default(),
        })
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<String, Session>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ouvrir_session(&self, minutes: u64) -> String {
        let jeton = nouveau_jeton();
        let mut session = Session { fin: None, message: None };
        session.prolonger(minutes);
        let mut sessions = self.sessions();
        sessions.retain(|_, s| s.valide());
        sessions.insert(jeton.clone(), session);
        jeton
    }
}

/// Texte impossible à deviner.
fn nouveau_jeton() -> String {
    format!("{:032x}{:032x}", rand::random::<u128>(), rand::random::<u128>())
}

pub fn routes(app: Arc<App>) -> Router {
    let protegees = Router::new()
        .route("/", get(routeurs::liste))
        .route("/deconnexion", post(acces::deconnexion))
        .route("/modeles", get(impression::modeles).post(impression::enregistrer_modele))
        .route("/parametres", get(parametres::page).post(parametres::enregistrer))
        .route("/parametres/telephone", post(parametres::acces_telephone))
        .route("/parametres/sauvegarde.json", get(parametres::sauvegarder))
        .route("/parametres/restaurer", post(parametres::restaurer))
        .route("/routeurs/nouveau", get(routeurs::nouveau).post(routeurs::enregistrer))
        .route("/r/{r}/modifier", get(routeurs::modifier).post(routeurs::enregistrer))
        .route("/r/{r}/supprimer", post(routeurs::supprimer))
        .route("/r/{r}/etat.json", get(routeurs::etat))
        .route("/r/{r}", get(accueil::page))
        .route("/r/{r}/plus", get(accueil::plus))
        .route("/r/{r}/generer", get(tickets::formulaire).post(tickets::generer))
        .route("/r/{r}/tickets", get(comptes::liste).post(comptes::agir))
        .route("/r/{r}/tickets/nouveau", get(comptes::nouveau).post(comptes::ajouter))
        .route("/r/{r}/tickets/{id}", get(comptes::fiche).post(comptes::modifier))
        .route("/r/{r}/lots", get(tickets::lots))
        .route("/r/{r}/lots/supprimer", post(tickets::supprimer_lot))
        .route("/r/{r}/imprimer", get(impression::imprimer_lot).post(impression::imprimer_choix))
        .route("/r/{r}/profils", get(forfaits::liste))
        .route("/r/{r}/profils/moniteur", post(forfaits::installer_moniteur))
        .route("/r/{r}/profils/nouveau", get(forfaits::nouveau).post(forfaits::enregistrer))
        .route("/r/{r}/profils/{id}", get(forfaits::fiche).post(forfaits::enregistrer))
        .route("/r/{r}/profils/{id}/relire", post(forfaits::relire))
        .route("/r/{r}/profils/{id}/supprimer", post(forfaits::supprimer))
        .route("/r/{r}/connectes", get(connectes::page))
        .route("/r/{r}/connectes/deconnecter", post(connectes::deconnecter))
        .route("/r/{r}/ventes", get(ventes::page))
        .route("/r/{r}/ventes/synchroniser", post(ventes::synchroniser_page))
        .route("/r/{r}/ventes/export.csv", get(ventes::export))
        .route("/r/{r}/journal", get(journal::page))
        .route("/r/{r}/journal/export.csv", get(journal::export))
        .route_layer(middleware::from_fn_with_state(app.clone(), exiger_session));

    Router::new()
        .merge(protegees)
        .route("/installation", get(acces::installation).post(acces::installer))
        .route("/connexion", get(acces::connexion).post(acces::connecter))
        .route("/nouveau-mot-de-passe", get(acces::oubli).post(acces::remplacer))
        .route("/static/{*fichier}", get(fichier_statique))
        .fallback(|| async { ErreurWeb::introuvable("Cette page n'existe pas.") })
        .layer(middleware::from_fn_with_state(app.clone(), proteger))
        .with_state(app)
}

/// Sert l'application jusqu'à la fin de `arret`. Commun au PC et à Android.
pub async fn servir(
    ecoute: tokio::net::TcpListener,
    base: Base,
    arret: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let port = ecoute.local_addr()?.port();
    let routes = routes(App::new(base, port));
    axum::serve(ecoute, routes.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(arret)
        .await
}

// --- Protections ---

/// Appliqué à toutes les requêtes, avant toute page.
async fn proteger(
    State(app): State<Arc<App>>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    requete: Request,
    suite: Next,
) -> Response {
    let refuser = |texte: &str| (StatusCode::FORBIDDEN, texte.to_string()).into_response();
    let telephone = app.base.acces_telephone().unwrap_or(false);
    if !client.ip().to_canonical().is_loopback() && !telephone {
        return refuser("L'accès depuis un autre appareil est désactivé dans les paramètres.");
    }
    let hote = entete(requete.headers(), header::HOST.as_str());
    if !hote_autorise(hote) {
        // Empêche un site malveillant de se faire passer pour cette adresse.
        return refuser("Ouvrez cette page avec localhost ou une adresse IP.");
    }
    if requete.method() == Method::POST {
        let origine = entete(requete.headers(), "origin");
        if !origine.is_empty() && origine != format!("http://{hote}") {
            return refuser("Formulaire envoyé depuis un autre site.");
        }
    }

    let statique = requete.uri().path().starts_with("/static/");
    let mut reponse = suite.run(requete).await;
    let entetes = reponse.headers_mut();
    let mut poser = |nom: &'static str, valeur: &'static str| {
        entetes.insert(nom, header::HeaderValue::from_static(valeur));
    };
    poser(
        "content-security-policy",
        "default-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
    );
    poser("x-content-type-options", "nosniff");
    poser("referrer-policy", "same-origin");
    poser("cache-control", if statique { "no-cache" } else { "no-store" });
    reponse
}

fn entete<'a>(entetes: &'a HeaderMap, nom: &str) -> &'a str {
    entetes.get(nom).and_then(|v| v.to_str().ok()).unwrap_or("")
}

fn hote_autorise(hote: &str) -> bool {
    let nom = match hote.rsplit_once(':') {
        Some((nom, port)) if port.chars().all(|c| c.is_ascii_digit()) => nom,
        _ => hote,
    };
    nom == "localhost" || nom.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
}

fn jeton_du_cookie(entetes: &HeaderMap) -> Option<String> {
    entete(entetes, header::COOKIE.as_str()).split(';').find_map(|c| {
        let (nom, valeur) = c.trim().split_once('=')?;
        (nom == COOKIE).then(|| valeur.to_string())
    })
}

#[derive(Clone)]
struct Jeton(String);

async fn exiger_session(
    State(app): State<Arc<App>>,
    mut requete: Request,
    suite: Next,
) -> Response {
    let minutes = app.base.preferences().unwrap_or_default().deconnexion;
    let jeton = jeton_du_cookie(requete.headers()).filter(|j| {
        let mut sessions = app.sessions();
        let session = sessions.get_mut(j).filter(|s| s.valide());
        session.map(|s| s.prolonger(minutes)).is_some()
    });
    match jeton {
        Some(jeton) => {
            requete.extensions_mut().insert(Jeton(jeton));
            suite.run(requete).await
        }
        None => Redirect::to("/connexion").into_response(),
    }
}

// --- Contexte d'une page ---

/// Ce dont chaque page a besoin : l'application, la session et le routeur de l'adresse.
pub struct Contexte {
    pub app: Arc<App>,
    pub preferences: Preferences,
    /// Vrai sur un téléphone : pages du dossier `templates/mobile`.
    mobile: bool,
    jeton: String,
    routeur: Option<Routeur>,
}

impl FromRequestParts<Arc<App>> for Contexte {
    type Rejection = ErreurWeb;

    async fn from_request_parts(p: &mut Parts, app: &Arc<App>) -> Result<Self, ErreurWeb> {
        let Some(Jeton(jeton)) = p.extensions.get::<Jeton>().cloned() else {
            return Err(ErreurWeb::new(StatusCode::UNAUTHORIZED, "Connexion requise."));
        };
        let Path(parametres) = Path::<HashMap<String, String>>::from_request_parts(p, app)
            .await
            .unwrap_or_else(|_| Path(HashMap::new()));
        let routeur = match parametres.get("r") {
            None => None,
            Some(id) => {
                let routeur = id.parse().ok().map(|id| app.base.routeur(id)).transpose()?.flatten();
                Some(routeur.ok_or_else(|| ErreurWeb::introuvable("Ce routeur n'existe pas."))?)
            }
        };
        Ok(Contexte {
            app: app.clone(),
            preferences: app.base.preferences()?,
            mobile: est_mobile(&p.headers),
            jeton,
            routeur,
        })
    }
}

/// Tous les navigateurs de téléphone, et la WebView de l'appli Android, l'écrivent.
fn est_mobile(entetes: &HeaderMap) -> bool {
    entete(entetes, header::USER_AGENT.as_str()).contains("Mobile")
}

impl Contexte {
    pub fn routeur(&self) -> Result<&Routeur, ErreurWeb> {
        self.routeur.as_ref().ok_or_else(|| ErreurWeb::introuvable("Aucun routeur choisi."))
    }

    /// Prépare ce que toutes les pages affichent : menu, titre, message.
    fn cadre(&self, titre: &str, actif: &'static str) -> Cadre {
        let message = self.app.sessions().get_mut(&self.jeton).and_then(|s| s.message.take());
        Cadre {
            titre: titre.to_string(),
            actif,
            preferences: self.preferences.clone(),
            routeur: self.routeur.clone(),
            mobile: self.mobile,
            message,
        }
    }

    /// Note une action dans le journal du routeur. Un échec ici ne bloque pas l'action.
    fn noter(&self, texte: String) {
        if let Some(r) = &self.routeur {
            let texte = format!("{texte} par {}", texte::majuscule(&self.preferences.utilisateur));
            if let Err(e) = self.app.base.noter(r.id, &texte) {
                eprintln!("Journal : {e:#}");
            }
        }
    }

    /// Redirige en affichant un message sur la page suivante.
    fn aller(&self, adresse: &str, texte: impl Into<String>) -> Response {
        self.aller_avec(adresse, false, texte.into())
    }

    fn aller_erreur(&self, adresse: &str, texte: impl Into<String>) -> Response {
        self.aller_avec(adresse, true, texte.into())
    }

    fn aller_avec(&self, adresse: &str, erreur: bool, texte: String) -> Response {
        if let Some(session) = self.app.sessions().get_mut(&self.jeton) {
            session.message = Some(Message { erreur, texte });
        }
        Redirect::to(adresse).into_response()
    }
}

pub struct Cadre {
    pub titre: String,
    pub actif: &'static str,
    pub preferences: Preferences,
    /// `None` hors de la session d'un routeur.
    pub routeur: Option<Routeur>,
    pub mobile: bool,
    pub message: Option<Message>,
}

// Raccourcis utilisés dans les modèles HTML.
impl Cadre {
    pub fn argent(&self, montant: impl std::fmt::Display) -> String {
        texte::argent(montant, &self.preferences.monnaie)
    }

    pub fn icone(&self, nom: &str) -> String {
        texte::icone(nom)
    }

    pub fn utilisateur(&self) -> String {
        texte::majuscule(&self.preferences.utilisateur)
    }

    /// Adresse de la session ouverte : "/r/1".
    pub fn session(&self) -> String {
        self.routeur.as_ref().map_or(String::new(), |r| format!("/r/{}", r.id))
    }

    pub fn nom_routeur(&self) -> &str {
        self.routeur.as_ref().map_or("", |r| &r.nom)
    }
}

/// Une page a les mêmes données sur PC et sur téléphone, mais deux dessins.
///
/// `page!(PageX, "bureau/x.html", "mobile/x.html" { champ: Type })` crée la structure `PageX`
/// et choisit le modèle HTML au moment de l'affichage.
macro_rules! page {
    ($nom:ident, $bureau:tt, $mobile:tt { $($(#[$note:meta])* $champ:ident: $genre:ty),* $(,)? }) => {
        struct $nom {
            cadre: Cadre,
            $($(#[$note])* $champ: $genre,)*
        }

        impl DeuxDessins for $nom {
            fn html(self) -> askama::Result<String> {
                #[derive(Template)]
                #[template(path = $bureau)]
                #[allow(dead_code)] // un dessin peut ne pas tout afficher
                struct Bureau { cadre: Cadre, $($champ: $genre,)* }

                #[derive(Template)]
                #[template(path = $mobile)]
                #[allow(dead_code)]
                struct Mobile { cadre: Cadre, $($champ: $genre,)* }

                let $nom { cadre, $($champ,)* } = self;
                if cadre.mobile {
                    Mobile { cadre, $($champ,)* }.render()
                } else {
                    Bureau { cadre, $($champ,)* }.render()
                }
            }
        }
    };
}
use page;

trait DeuxDessins {
    fn html(self) -> askama::Result<String>;
}

// --- Réponses et erreurs ---

type Page = Result<Response, ErreurWeb>;

fn afficher(page: impl DeuxDessins) -> Page {
    Ok(Html(page.html()?).into_response())
}

#[derive(Debug)]
pub struct ErreurWeb {
    code: StatusCode,
    texte: String,
}

impl ErreurWeb {
    fn new(code: StatusCode, texte: impl Into<String>) -> Self {
        ErreurWeb { code, texte: texte.into() }
    }

    fn introuvable(texte: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, texte)
    }

    fn saisie(texte: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, texte)
    }
}

impl From<routeros::Erreur> for ErreurWeb {
    fn from(e: routeros::Erreur) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, e.to_string())
    }
}

impl From<anyhow::Error> for ErreurWeb {
    fn from(e: anyhow::Error) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

impl From<askama::Error> for ErreurWeb {
    fn from(e: askama::Error) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

#[derive(Template)]
#[template(path = "commun/erreur.html")]
struct PageErreur {
    texte: String,
}

impl IntoResponse for ErreurWeb {
    fn into_response(self) -> Response {
        let page = PageErreur { texte: self.texte.clone() };
        match page.render() {
            Ok(html) => (self.code, Html(html)).into_response(),
            Err(_) => (self.code, self.texte).into_response(),
        }
    }
}

/// Termine le travail même si le navigateur ferme la page entre-temps.
/// Sans cela, une création de tickets serait coupée au milieu.
async fn jusqu_au_bout<T: Send + 'static>(
    travail: impl Future<Output = T> + Send + 'static,
) -> Result<T, ErreurWeb> {
    tokio::spawn(travail)
        .await
        .map_err(|e| ErreurWeb::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

// --- Fichiers intégrés au programme ---

macro_rules! fichiers {
    ($demande:expr, $($nom:literal => $genre:literal),* $(,)?) => {
        match $demande {
            $($nom => ($genre, &include_bytes!(concat!("../../static/", $nom))[..]),)*
            _ => return StatusCode::NOT_FOUND.into_response(),
        }
    };
}

async fn fichier_statique(Path(fichier): Path<String>) -> Response {
    let (genre, contenu): (&str, &'static [u8]) = fichiers!(fichier.as_str(),
        "commun.css" => "text/css",
        "bureau.css" => "text/css",
        "mobile.css" => "text/css",
        "tickets.css" => "text/css",
        "app.js" => "text/javascript",
        "icone.svg" => "image/svg+xml",
        "app.webmanifest" => "application/manifest+json",
        "polices/inter.woff2" => "font/woff2",
        "polices/bricolage.woff2" => "font/woff2",
        "polices/plex-mono.woff2" => "font/woff2",
        "polices/LICENCES.txt" => "text/plain; charset=utf-8",
    );
    ([(header::CONTENT_TYPE, genre)], contenu).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotes() {
        for bon in ["localhost:8090", "127.0.0.1:8090", "192.168.88.20", "[::1]:8090"] {
            assert!(hote_autorise(bon), "{bon}");
        }
        for mauvais in ["", "exemple.com", "localhost.exemple.com:8090"] {
            assert!(!hote_autorise(mauvais), "{mauvais}");
        }
    }

    #[test]
    fn deconnexion_automatique() {
        let mut s = Session { fin: Some(Instant::now()), message: None };
        assert!(!s.valide());
        s.prolonger(15);
        assert!(s.valide());
        s.prolonger(0);
        assert!(s.fin.is_none() && s.valide());
    }
}
