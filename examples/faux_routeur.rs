//! Faux routeur MikroTik, pour essayer l'application sans toucher au vrai.
//!
//! Lancer : `cargo run --example faux_routeur`
//! Puis ajouter dans l'application un routeur à l'adresse 127.0.0.1:18728
//! (utilisateur `admin`, mot de passe `test`).

use mikrotik_tickets::routeros::{coder_phrase, lire_phrase};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

type Ligne = HashMap<String, String>;

/// Chaque menu du routeur ("/ip/hotspot/user"...) est une liste de lignes.
pub type Menus = Arc<Mutex<HashMap<String, Vec<Ligne>>>>;

fn ligne(champs: &[(&str, &str)]) -> Ligne {
    champs.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
}

pub fn menus() -> Menus {
    let entete = |texte: &str| format!(":put (\",{texte},\"); :local demo 1");
    let profil = |id: &str, nom: &str, script: String| {
        let mut l = ligne(&[
            (".id", id), ("name", nom), ("default", "false"), ("shared-users", "1"),
            ("rate-limit", "1M/2M"), ("address-pool", "none"),
        ]);
        l.insert("on-login".into(), script);
        l
    };
    let aujourdhui = chrono::Local::now().format("%b/%d/%Y").to_string().to_lowercase();
    let demain = (chrono::Local::now() + chrono::Duration::days(1)).format("%Y-%m-%d %H:%M:%S").to_string();
    let mois = chrono::Local::now().format("%b%Y").to_string().to_lowercase();
    let vente = |id: &str, heure: &str, code: &str, prix: &str, nom: &str| {
        let texte = format!("{aujourdhui}-|-{heure}-|-{code}-|-{prix}-|-10.5.0.9-|-AA:BB:CC:00:11:22-|-1d-|-{nom}-|-vc-100-12.01.26-");
        ligne(&[(".id", id), ("name", &texte), ("owner", &mois), ("comment", "mikhmon")])
    };
    let mut m = HashMap::new();
    m.insert("/system/identity".into(), vec![ligne(&[("name", "Routeur de démonstration")])]);
    m.insert("/system/resource".into(), vec![ligne(&[
        ("board-name", "Faux RB951"), ("version", "7.24 (démo)"), ("cpu-load", "7"),
        ("uptime", "3d4h"), ("free-memory", "67108864"), ("total-memory", "134217728"),
        ("free-hdd-space", "92274688"), ("total-hdd-space", "134217728"),
    ])]);
    m.insert("/ip/hotspot".into(), vec![ligne(&[(".id", "*1"), ("name", "hotspot1")])]);
    m.insert("/ip/pool".into(), vec![ligne(&[(".id", "*1"), ("name", "hs-pool")])]);
    m.insert("/queue/simple".into(), vec![]);
    m.insert("/system/scheduler".into(), vec![]);
    m.insert("/ip/hotspot/user/profile".into(), vec![
        ligne(&[(".id", "*0"), ("name", "default"), ("default", "true"), ("shared-users", "1")]),
        profil("*1", "1h", entete("ntfc,100,1d,100,,Disable,Disable")),
        profil("*2", "24h", entete("ntfc,200,2d,200,,Disable,Disable")),
        profil("*3", "special", ":log info \"script maison\"".into()),
    ]);
    m.insert("/ip/hotspot/user".into(), vec![
        ligne(&[(".id", "*0"), ("name", "default-trial"), ("uptime", "0s")]),
        ligne(&[(".id", "*1"), ("name", "ancien"), ("password", "ancien"), ("profile", "1h"),
            ("uptime", "1h"), ("limit-uptime", "1s"), ("comment", "jan/02/2026 10:00:00 N")]),
        ligne(&[(".id", "*2"), ("name", "abc42"), ("password", "abc42"), ("profile", "24h"),
            ("uptime", "12m30s"), ("comment", &demain)]),
    ]);
    m.insert("/ip/hotspot/active".into(), vec![ligne(&[
        (".id", "*A1"), ("user", "abc42"), ("address", "10.5.0.9"),
        ("mac-address", "AA:BB:CC:00:11:22"), ("uptime", "12m30s"), ("bytes-in", "1048576"),
        ("bytes-out", "52428800"),
    ])]);
    m.insert("/log".into(), vec![
        ligne(&[("time", "10:00:00"), ("topics", "system,info"), ("message", "hors sujet")]),
        ligne(&[("time", "10:01:00"), ("topics", "hotspot,info,debug"), ("message", "abc42 (10.5.0.9): logged in")]),
        ligne(&[("time", "10:02:00"), ("topics", "hotspot,info,debug"), ("message", "zz81kp (10.5.0.10): login failed: invalid username or password")]),
    ]);
    m.insert("/system/script".into(), vec![
        vente("*1", "08:12:00", "abc42", "100", "1h"),
        vente("*2", "09:30:00", "fgh57", "200", "24h"),
    ]);
    Arc::new(Mutex::new(m))
}

/// Répond à une commande par une liste de phrases.
fn repondre(menus: &Menus, mots: &[String]) -> Vec<Vec<String>> {
    let fin = || vec!["!done".to_string()];
    let refus = |m: &str| vec![vec!["!trap".into(), format!("=message={m}")], fin()];
    let mut attributs = Ligne::new();
    let mut filtres = Vec::new();
    for mot in &mots[1..] {
        if let Some((n, v)) = mot.strip_prefix('=').and_then(|m| m.split_once('=')) {
            attributs.insert(n.into(), v.into());
        } else if let Some((n, v)) = mot.strip_prefix('?').and_then(|m| m.split_once('=')) {
            filtres.push((n.to_string(), v.to_string()));
        }
    }
    let Some((menu, verbe)) = mots[0].rsplit_once('/') else {
        return refus("no such command");
    };
    let mut menus = menus.lock().unwrap();
    let Some(lignes) = menus.get_mut(menu) else {
        return refus("no such command prefix");
    };
    if verbe == "print" {
        let vide = String::new();
        let choisies: Vec<&Ligne> = lignes
            .iter()
            .filter(|l| filtres.iter().all(|(n, v)| l.get(n).unwrap_or(&vide) == v))
            .collect();
        if attributs.contains_key("count-only") {
            return vec![vec!["!done".into(), format!("=ret={}", choisies.len())]];
        }
        let champs = attributs.get(".proplist").cloned();
        let garder = |n: &str| champs.as_ref().is_none_or(|c| c.split(',').any(|x| x == n));
        let mut reponse: Vec<Vec<String>> = choisies
            .iter()
            .map(|l| {
                let champs = l.iter().filter(|(n, _)| garder(n)).map(|(n, v)| format!("={n}={v}"));
                std::iter::once("!re".to_string()).chain(champs).collect()
            })
            .collect();
        if reponse.is_empty() {
            reponse.push(vec!["!empty".into()]); // comme RouterOS 7.18 et suivants
        }
        reponse.push(fin());
        return reponse;
    }
    if verbe == "add" {
        if lignes.iter().any(|l| l.get("name") == attributs.get("name")) {
            return refus("failure: already have user with this name for this server");
        }
        let id = format!("*{:X}", 0x100 + lignes.len() + rand::random_range(0..0xFFFFF) * 0x1000);
        attributs.insert(".id".into(), id.clone());
        if menu == "/ip/hotspot/user" {
            attributs.insert("uptime".into(), "0s".into());
        }
        lignes.push(attributs);
        return vec![vec!["!done".into(), format!("=ret={id}")]];
    }
    let id = attributs.get(".id").cloned();
    let Some(i) = lignes.iter().position(|l| l.get(".id") == id.as_ref()) else {
        return refus("no such item");
    };
    match verbe {
        "set" => lignes[i].extend(attributs),
        "remove" => drop(lignes.remove(i)),
        "enable" => drop(lignes[i].insert("disabled".into(), "false".into())),
        "disable" => drop(lignes[i].insert("disabled".into(), "true".into())),
        "reset-counters" => drop(lignes[i].insert("uptime".into(), "0s".into())),
        _ => return refus("no such command"),
    }
    vec![fin()]
}

async fn dialoguer(flux: TcpStream, menus: Menus) -> std::io::Result<()> {
    let mut flux = BufReader::new(flux);
    let mut identifie = false;
    loop {
        let mots = lire_phrase(&mut flux).await?;
        if mots.is_empty() {
            continue;
        }
        let phrases = if mots[0] == "/login" {
            identifie = mots.contains(&"=name=admin".into()) && mots.contains(&"=password=test".into());
            if identifie {
                vec![vec!["!done".to_string()]]
            } else {
                vec![
                    vec!["!trap".into(), "=message=invalid user name or password (6)".into()],
                    vec!["!done".into()],
                ]
            }
        } else if identifie {
            repondre(&menus, &mots)
        } else {
            vec![vec!["!fatal".into(), "not logged in".into()]]
        };
        // Un seul envoi : plusieurs petits paquets attendraient 40 ms chacun.
        let octets: Vec<u8> = phrases.iter().flat_map(|p| coder_phrase(p)).collect();
        flux.get_mut().write_all(&octets).await?;
    }
}

pub async fn servir(ecoute: TcpListener, menus: Menus) {
    while let Ok((flux, _)) = ecoute.accept().await {
        let menus = menus.clone();
        tokio::spawn(async move { dialoguer(flux, menus).await });
    }
}

#[tokio::main]
#[allow(dead_code)] // inutilisé quand ce fichier est repris par les tests
async fn main() -> std::io::Result<()> {
    let ecoute = TcpListener::bind("127.0.0.1:18728").await?;
    println!("Faux routeur sur 127.0.0.1:18728 (admin / test). Ctrl+C pour arrêter.");
    servir(ecoute, menus()).await;
    Ok(())
}
