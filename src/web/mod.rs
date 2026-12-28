//! Interface web : routes, sessions et protections.

mod acces;
mod comptes;
mod forfaits;
mod routeurs;
mod tickets;
mod ventes;

use crate::{
    base::{Base, Routeur},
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

const DUREE_SESSION: Duration = Duration::from_secs(12 * 3600);
const COOKIE: &str = "tickets_session";

/// État partagé par toutes les pages.
pub struct App {
    pub base: Base,
    pub port: u16,
    sessions: Mutex<HashMap<String, Session>>,
    echecs: Mutex<(u32, Option<Instant>)>,
}

struct Session {
    fin: Instant,
    /// Message affiché une seule fois sur la page suivante.
    message: Option<Message>,
}

#[derive(Clone)]
pub struct Message {
    pub erreur: bool,
    pub texte: String,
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

    fn ouvrir_session(&self) -> String {
        let jeton = format!("{:032x}{:032x}", rand::random::<u128>(), rand::random::<u128>());
        let mut sessions = self.sessions();
        sessions.retain(|_, s| s.fin > Instant::now());
        let session = Session { fin: Instant::now() + DUREE_SESSION, message: None };
        sessions.insert(jeton.clone(), session);
        jeton
    }
}

pub fn routes(app: Arc<App>) -> Router {
    let protegees = Router::new()
        .route("/", get(routeurs::accueil))
        .route("/deconnexion", post(acces::deconnexion))
        .route("/reglages", get(routeurs::reglages))
        .route("/reglages/mot-de-passe", post(acces::changer_mot_de_passe))
        .route("/reglages/telephone", post(routeurs::acces_telephone))
        .route("/routeurs/nouveau", get(routeurs::nouveau).post(routeurs::enregistrer))
        .route("/r/{r}/reglages", get(routeurs::modifier).post(routeurs::enregistrer))
        .route("/r/{r}/tester", post(routeurs::tester))
        .route("/r/{r}/supprimer", post(routeurs::supprimer))
        .route("/r/{r}", get(routeurs::tableau_de_bord))
        .route("/r/{r}/journal", get(routeurs::journal))
        .route("/r/{r}/connectes", get(comptes::connectes))
        .route("/r/{r}/connectes/deconnecter", post(comptes::deconnecter))
        .route("/r/{r}/comptes", get(comptes::liste).post(comptes::agir))
        .route("/r/{r}/comptes/nouveau", get(comptes::nouveau).post(comptes::ajouter))
        .route("/r/{r}/comptes/{id}", get(comptes::fiche).post(comptes::modifier))
        .route("/r/{r}/generer", get(tickets::formulaire).post(tickets::generer))
        .route("/r/{r}/lots", get(tickets::lots))
        .route("/r/{r}/lots/supprimer", post(tickets::supprimer_lot))
        .route("/r/{r}/imprimer", get(tickets::imprimer))
        .route("/r/{r}/forfaits", get(forfaits::liste))
        .route("/r/{r}/forfaits/moniteur", post(forfaits::installer_moniteur))
        .route("/r/{r}/forfaits/nouveau", get(forfaits::nouveau).post(forfaits::enregistrer))
        .route("/r/{r}/forfaits/{id}", get(forfaits::fiche).post(forfaits::enregistrer))
        .route("/r/{r}/forfaits/{id}/relire", post(forfaits::relire))
        .route("/r/{r}/forfaits/{id}/supprimer", post(forfaits::supprimer))
        .route("/r/{r}/ventes", get(ventes::page))
        .route("/r/{r}/ventes/synchroniser", post(ventes::synchroniser_page))
        .route("/r/{r}/ventes/export.csv", get(ventes::export))
        .route_layer(middleware::from_fn_with_state(app.clone(), exiger_session));

    Router::new()
        .merge(protegees)
        .route("/installation", get(acces::installation).post(acces::installer))
        .route("/connexion", get(acces::connexion).post(acces::connecter))
        .route("/static/{fichier}", get(fichier_statique))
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
        return refuser("L'accès depuis un autre appareil est désactivé dans les réglages.");
    }
    let hote = entete(requete.headers(), header::HOST.as_str());
    if !hote_autorise(hote) {
        // Empêche un site malveillant de se faire passer pour cette adresse.
        return refuser("Ouvre cette page avec localhost ou une adresse IP.");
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
    let jeton = jeton_du_cookie(requete.headers()).filter(|j| {
        app.sessions().get(j).is_some_and(|s| s.fin > Instant::now())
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
        Ok(Contexte { app: app.clone(), jeton, routeur })
    }
}

impl Contexte {
    pub fn routeur(&self) -> Result<&Routeur, ErreurWeb> {
        self.routeur.as_ref().ok_or_else(|| ErreurWeb::introuvable("Aucun routeur choisi."))
    }

    /// Prépare le cadre commun (menu, titre, message).
    fn cadre(&self, titre: &str, actif: &'static str) -> Result<Cadre, ErreurWeb> {
        let message = self.app.sessions().get_mut(&self.jeton).and_then(|s| s.message.take());
        Ok(Cadre {
            titre: titre.to_string(),
            actif,
            routeurs: self.app.base.routeurs()?,
            routeur: self.routeur.clone(),
            message,
        })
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
    pub routeurs: Vec<Routeur>,
    pub routeur: Option<Routeur>,
    pub message: Option<Message>,
}

// --- Réponses et erreurs ---

type Page = Result<Response, ErreurWeb>;

fn afficher(modele: impl Template) -> Page {
    Ok(Html(modele.render()?).into_response())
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
#[template(path = "erreur.html")]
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

async fn fichier_statique(Path(fichier): Path<String>) -> Response {
    let (genre, contenu): (&str, &'static [u8]) = match fichier.as_str() {
        "style.css" => ("text/css", include_bytes!("../../static/style.css")),
        "tickets.css" => ("text/css", include_bytes!("../../static/tickets.css")),
        "app.js" => ("text/javascript", include_bytes!("../../static/app.js")),
        "icone.svg" => ("image/svg+xml", include_bytes!("../../static/icone.svg")),
        "app.webmanifest" => {
            ("application/manifest+json", include_bytes!("../../static/app.webmanifest"))
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(header::CONTENT_TYPE, genre)], contenu).into_response()
}

// --- Mise en forme, utilisée dans les modèles HTML ---

/// 12500, "Fcfa" → "12 500 Fcfa"
pub fn argent(montant: impl std::borrow::Borrow<i64>, monnaie: &str) -> String {
    let montant = *montant.borrow(); // accepte aussi bien `i64` que `&i64`
    let chiffres = montant.unsigned_abs().to_string();
    let mut texte = String::from(if montant < 0 { "-" } else { "" });
    for (i, c) in chiffres.chars().enumerate() {
        if i > 0 && (chiffres.len() - i) % 3 == 0 {
            texte.push('\u{a0}'); // espace insécable
        }
        texte.push(c);
    }
    format!("{texte}\u{a0}{monnaie}").trim_end().to_string()
}

/// 1610612736 → "1.5 Go"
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
    let texte = format!("{valeur:.1}");
    format!("{}\u{a0}{unite}", texte.trim_end_matches(".0"))
}

/// Limite de données saisie en deux champs : "1.5" et "go".
fn lire_octets(valeur: &str, unite: &str) -> Result<u64, ErreurWeb> {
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

/// Vérifie une durée facultative et la rend en minuscules.
fn lire_duree(texte: &str, nom: &str) -> Result<String, ErreurWeb> {
    let texte = texte.trim().to_lowercase();
    if texte.is_empty() || crate::duree::secondes(&texte).is_some() {
        return Ok(texte);
    }
    Err(ErreurWeb::saisie(format!("{nom} invalide : écris par exemple 1h, 1d ou 7d.")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mise_en_forme() {
        assert_eq!(argent(1234567, "Fcfa"), "1\u{a0}234\u{a0}567\u{a0}Fcfa");
        assert_eq!(argent(100, ""), "100");
        assert_eq!(octets(&0), "0\u{a0}o");
        assert_eq!(octets(&1_610_612_736), "1.5\u{a0}Go");
        assert_eq!(lire_octets("1,5", "go").unwrap(), 1_610_612_736);
        assert!(lire_octets("-1", "go").is_err());
    }

    #[test]
    fn hotes() {
        for bon in ["localhost:8090", "127.0.0.1:8090", "192.168.88.20", "[::1]:8090"] {
            assert!(hote_autorise(bon), "{bon}");
        }
        for mauvais in ["", "exemple.com", "localhost.exemple.com:8090"] {
            assert!(!hote_autorise(mauvais), "{mauvais}");
        }
    }
}
