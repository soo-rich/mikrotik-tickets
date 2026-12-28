//! Pont entre l'appli Android (Java) et le programme Rust.

use anyhow::Result;
use jni::{
    JNIEnv,
    objects::{JClass, JString},
    sys::{jint, jstring},
};
use mikrotik_tickets::{base::Base, web};
use std::{net::TcpListener, path::Path, sync::Mutex};

/// Port du serveur, une fois lancé. Android peut recréer l'écran sans relancer le programme.
static PORT: Mutex<Option<u16>> = Mutex::new(None);

/// `Principale.demarrer(String base)` côté Java. Renvoie le port, ou lève une exception.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_soorich_tickets_Principale_demarrer(
    mut env: JNIEnv,
    _: JClass,
    base: JString,
) -> jint {
    let resultat = env
        .get_string(&base)
        .map_err(anyhow::Error::from)
        .and_then(|chemin| demarrer(Path::new(&String::from(chemin))));
    match resultat {
        Ok(port) => port.into(),
        Err(e) => {
            let _ = env.throw_new("java/lang/IllegalStateException", format!("{e:#}"));
            0
        }
    }
}

/// `Principale.autoriserNouveauMotDePasse()` : appelée après le déverrouillage du téléphone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_soorich_tickets_Principale_autoriserNouveauMotDePasse(
    env: JNIEnv,
    _: JClass,
) -> jstring {
    // En cas d'échec, Java reçoit `null` et l'exception de la machine Java.
    env.new_string(web::autoriser_nouveau_mot_de_passe()).map_or(std::ptr::null_mut(), |t| t.into_raw())
}

fn demarrer(chemin: &Path) -> Result<u16> {
    let mut deja = PORT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(port) = *deja {
        return Ok(port);
    }
    let base = Base::ouvrir(chemin)?;
    // Si une autre appli occupe le port habituel, le système en choisit un libre.
    let ecoute = TcpListener::bind(("0.0.0.0", 8090)).or_else(|_| TcpListener::bind(("0.0.0.0", 0)))?;
    ecoute.set_nonblocking(true)?;
    let port = ecoute.local_addr()?.port();
    let moteur = tokio::runtime::Runtime::new()?;
    std::thread::spawn(move || {
        moteur.block_on(async {
            let ecoute = tokio::net::TcpListener::from_std(ecoute)?;
            web::servir(ecoute, base, std::future::pending()).await
        })
    });
    *deja = Some(port);
    Ok(port)
}
