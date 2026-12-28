# Guichet WiFi

Crée, imprime et suit les tickets d'un hotspot MikroTik. Remplace Mikhmon, sans PHP.

## Installer

Télécharge le fichier de ton système dans **Releases** :

| Système | Fichier | Installation |
|---|---|---|
| Windows 10/11 | `mikrotik-tickets-windows-x86_64.exe` | Double-clic. Garde la fenêtre noire ouverte : la fermer arrête l'application. |
| Linux | `mikrotik-tickets-linux-x86_64.tar.gz` | Extrais l'archive, puis lance `./installer.sh`. |
| Android 8 ou plus | `mikrotik-tickets-android.apk` | Ouvre le fichier et autorise l'installation. |

- Windows affiche un avertissement, car le programme n'a pas de signature payante :
  « Informations complémentaires » puis « Exécuter quand même ».
- Chaque appareil a sa propre base : les routeurs ajoutés sur le PC n'apparaissent pas sur le téléphone.
- Désinstaller l'appli Android efface sa base. Une mise à jour la conserve.

## Utiliser

Sous Linux, ouvre **Guichet WiFi** dans le menu des applications. L'application reste active après
la fermeture de la fenêtre ; pour l'arrêter : `pkill mikrotik-tickets`.

Après une modification du code, relance `./installer.sh` (puis `pkill mikrotik-tickets`
pour que la nouvelle version soit prise en compte).

```bash
mikrotik-tickets --aide                               # toutes les commandes
mikrotik-tickets importer <dossier mikhmon>           # routeurs et forfaits
mikrotik-tickets importer-ventes <fichier.csv> <nom>  # historique des ventes
mikrotik-tickets mot-de-passe                         # mot de passe oublié
```

## Données

Tout est dans un seul fichier, à sauvegarder : `~/.local/share/mikrotik-tickets/donnees.db`
(sous Windows, `%LOCALAPPDATA%\mikrotik-tickets\donnees.db`).
Il contient les mots de passe des routeurs en clair (l'application doit les envoyer au
routeur) ; il n'est lisible que par ton compte. Ne le partage pas.

## Fonctionnement

- Les tickets et les ventes gardent le format de Mikhmon : les deux programmes peuvent
  servir en même temps.
- À la première connexion d'un client, un script du routeur (`on-login`) écrit la date
  d'expiration dans le commentaire du compte et enregistre la vente.
- Toutes les 5 minutes, un autre script bloque les comptes expirés, sans les supprimer.
- RouterOS 7.24 met environ 30 s à renvoyer un script `on-login` : l'application en garde
  une copie. Après une modification dans Winbox, utilise « Relire sur le routeur ».

## Publier une version

GitHub Actions (`.github/workflows/publier.yml`) teste et fabrique les trois programmes à chaque
envoi sur `main`. Pour les publier dans Releases :

1. Change `version` dans `Cargo.toml`, lance `cargo build`, puis enregistre `Cargo.toml` et `Cargo.lock` dans Git.
2. Envoie une étiquette du même numéro : `git tag v0.2.0 && git push origin main v0.2.0`.

Une seule fois, il faut donner à GitHub la clé qui signe l'APK, dans
**Settings → Secrets and variables → Actions** :

- `ANDROID_CLE` : le résultat de `base64 -w0 cle.p12`
- `ANDROID_CLE_MOT_DE_PASSE` : son mot de passe

Garde une copie de cette clé : sans elle, Android refuse les mises à jour de l'appli.

## Appli Android

Le téléphone fait tourner le même programme Rust (`android/natif`), affiché par un petit
écran Java (`android/app`). Pour fabriquer l'APK : `android/construire.sh`.

## Apprendre avec ce code

Ordre de lecture : `codes.rs` → `duree.rs` → `routeros.rs` → `hotspot.rs` → `preferences.rs` → `base.rs` → `web/`.

Chaque page a une seule structure Rust et deux dessins : `templates/bureau/` pour le PC et
`templates/mobile/` pour le téléphone (choisi quand le navigateur annonce « Mobile »). Les morceaux
partagés sont dans `templates/commun/`. La macro `page!` de `web/mod.rs` fait le lien.

Un faux routeur permet d'essayer sans risque :

```bash
cargo run --example faux_routeur                     # terminal 1
cargo run -- --base /tmp/essai.db --port 8091        # terminal 2
```

Puis ajoute un routeur à l'adresse `127.0.0.1:18728`, utilisateur `admin`, mot de passe `test`.

Idées d'exercices, du plus simple au plus difficile :

1. `codes.rs` : ajouter un style « majuscules et minuscules », avec son test.
2. `duree.rs` : afficher « 1 h 30 » à la place de « 1 heure 30 min ».
3. `preferences.rs` et `tickets.css` : ajouter une cinquième couleur de ticket.
4. `ventes.rs` : ajouter le total par année.
5. Ajouter une page qui liste les appareils (`/ip/hotspot/host`).

Avant de garder une modification : `cargo test` et `cargo clippy`.
