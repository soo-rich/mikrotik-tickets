//! Point d'entrée : lit la ligne de commande, puis lance le serveur.

use anyhow::{Context, Result, bail};
use mikrotik_tickets::{
    base::Base,
    import,
    web,
};
use std::{path::PathBuf, process::Command};

const AIDE: &str = "\
Tickets hotspot pour MikroTik

  mikrotik-tickets [--ouvrir] [--port 8090]
      Lance l'application. --ouvrir affiche aussi la fenêtre
      (toujours le cas sous Windows).

  mikrotik-tickets importer <dossier mikhmon>
      Reprend les routeurs et les forfaits de Mikhmon.

  mikrotik-tickets importer-ventes <fichier.csv> <nom du routeur>
      Reprend l'historique des ventes.

  mikrotik-tickets mot-de-passe
      Remplace le mot de passe oublié de l'application.

Option commune : --base <fichier> pour utiliser une autre base de données.";

fn main() -> Result<()> {
    let resultat = executer();
    // Après un double-clic, Windows fermerait la console avant qu'on puisse lire l'erreur.
    if cfg!(windows) && std::env::args().len() == 1 && let Err(e) = &resultat {
        eprintln!("Erreur : {e:#}\n\nAppuie sur Entrée pour fermer.");
        let _ = std::io::stdin().read_line(&mut String::new());
        std::process::exit(1);
    }
    resultat
}

fn executer() -> Result<()> {
    let mut port: u16 = 8090;
    let mut ouvrir = cfg!(windows);
    let mut chemin: Option<PathBuf> = None;
    let mut mots = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(a) = arguments.next() {
        match a.as_str() {
            "--port" => port = arguments.next().context("--port attend un nombre")?.parse()?,
            "--base" => chemin = Some(arguments.next().context("--base attend un fichier")?.into()),
            "--ouvrir" => ouvrir = true,
            "--aide" | "--help" | "-h" => {
                println!("{AIDE}");
                return Ok(());
            }
            _ if a.starts_with('-') => bail!("option inconnue : {a}\n\n{AIDE}"),
            _ => mots.push(a),
        }
    }
    let base = Base::ouvrir(&chemin.map_or_else(Base::chemin_par_defaut, Ok)?)?;

    match mots.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => servir(base, port, ouvrir),
        ["importer", dossier] => {
            let noms = import::importer_mikhmon(&base, dossier.as_ref())?;
            println!("Routeurs importés : {}", noms.join(", "));
            Ok(())
        }
        ["importer-ventes", fichier, routeur] => {
            let (lues, ajoutees) = import::importer_ventes(&base, fichier.as_ref(), routeur)?;
            println!("{lues} ventes lues, {ajoutees} ajoutées");
            Ok(())
        }
        ["mot-de-passe"] => {
            println!("Nouveau mot de passe (il s'affichera à l'écran) :");
            let mut saisie = String::new();
            std::io::stdin().read_line(&mut saisie)?;
            let saisie = saisie.trim_end_matches(['\r', '\n']);
            if saisie.chars().count() < 8 {
                bail!("choisis au moins 8 caractères");
            }
            base.definir_mot_de_passe(saisie)?;
            println!("Mot de passe changé.");
            Ok(())
        }
        _ => bail!("commande inconnue\n\n{AIDE}"),
    }
}

#[tokio::main]
async fn servir(base: Base, port: u16, ouvrir: bool) -> Result<()> {
    let adresse = format!("http://localhost:{port}");
    // Les autres appareils sont refusés dans web::proteger, sauf si le réglage l'autorise.
    let ecoute = match tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
        Ok(ecoute) => ecoute,
        // Déjà lancée : on affiche simplement la fenêtre.
        Err(e) if ouvrir && e.kind() == std::io::ErrorKind::AddrInUse => {
            ouvrir_fenetre(&adresse);
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| format!("le port {port} n'est pas disponible")),
    };
    println!("Application prête : {adresse}  (ferme ce terminal ou Ctrl+C pour arrêter)");
    if ouvrir {
        ouvrir_fenetre(&adresse);
    }
    web::servir(ecoute, base, async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}

/// Ouvre l'application dans sa propre fenêtre si Chrome ou Edge est là, sinon dans le navigateur.
fn ouvrir_fenetre(adresse: &str) {
    let fenetre = format!("--app={adresse}");
    let ouverte = navigateurs().iter().any(|p| Command::new(p).arg(&fenetre).spawn().is_ok());
    if !ouverte && Command::new(OUVRIR_LIEN[0]).args(&OUVRIR_LIEN[1..]).arg(adresse).spawn().is_err() {
        eprintln!("Ouvrez {adresse} dans votre navigateur.");
    }
}

#[cfg(windows)]
const OUVRIR_LIEN: &[&str] = &["rundll32", "url.dll,FileProtocolHandler"];
#[cfg(not(windows))]
const OUVRIR_LIEN: &[&str] = &["xdg-open"];

/// Programmes capables d'afficher une page sans barre d'adresse.
#[cfg(windows)]
fn navigateurs() -> Vec<PathBuf> {
    // Ils ne sont pas dans le PATH : on essaie leurs dossiers d'installation.
    let dossiers = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"];
    ["Google/Chrome/Application/chrome.exe", "Microsoft/Edge/Application/msedge.exe"]
        .iter()
        .flat_map(|p| dossiers.iter().filter_map(move |d| Some(PathBuf::from(std::env::var_os(d)?).join(p))))
        .collect()
}

#[cfg(not(windows))]
fn navigateurs() -> Vec<PathBuf> {
    ["google-chrome", "chromium", "chromium-browser"].map(PathBuf::from).into()
}
