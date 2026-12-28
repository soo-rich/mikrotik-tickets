# Guichet WiFi

Créez, imprimez et suivez les tickets d'un hotspot MikroTik, depuis un PC ou un téléphone.

Guichet WiFi est écrit en Rust et peut remplacer Mikhmon : il garde le même format de tickets et de
ventes, sans PHP ni serveur à installer. L'application est en français.

*[English] Guichet WiFi creates, prints and tracks MikroTik hotspot vouchers on Windows, Linux and
Android. The interface is in French only for now.*

![Accueil sur PC : ventes du jour, état du routeur et clients connectés](docs/images/accueil.png)

<details>
<summary>Voir la création de tickets et l'application sur téléphone</summary>

![Création de tickets sur PC](docs/images/generer.png)

![Accueil, création et envoi d'un ticket sur téléphone](docs/images/telephone.png)

</details>

## Ce qu'il fait

- **Tickets :** création par lots, code unique ou nom + mot de passe, envoi au client depuis le téléphone.
- **Impression :** A4 en 3 ou 4 colonnes, rouleau de 58 mm, quatre couleurs, QR code en option.
- **Profils :** durée, débit, prix et nombre d'appareils par ticket.
- **Suivi :** clients connectés, ventes par jour, semaine ou mois, journal, export CSV.
- **Plusieurs routeurs** dans la même application.

## Installer

Téléchargez le fichier de votre système dans
[**Releases**](https://github.com/soo-rich/mikrotik-tickets/releases/latest) :

| Système | Fichier | Installation |
|---|---|---|
| Windows 10/11 (64 bits) | `mikrotik-tickets-windows-x86_64.exe` | Double-cliquez. Gardez la fenêtre noire ouverte : la fermer arrête l'application. |
| Linux (64 bits) | `mikrotik-tickets-linux-x86_64.tar.gz` | Extrayez l'archive, puis lancez `./installer.sh`. |
| Android 8 ou plus | `mikrotik-tickets-android.apk` | Ouvrez le fichier et autorisez l'installation. |

- Windows affiche un avertissement, car le programme n'a pas de signature payante :
  « Informations complémentaires », puis « Exécuter quand même ».
- Le fichier `SHA256SUMS` permet de vérifier les téléchargements.
- Chaque appareil a sa propre base : les routeurs ajoutés sur le PC n'apparaissent pas sur le téléphone.

**Mettre à jour :** installez la nouvelle version par-dessus l'ancienne, vos données restent. Sur
Android, ne désinstallez pas l'application : cela effacerait sa base.

## Premiers pas

**1. Préparez le routeur.** Le hotspot doit déjà fonctionner et l'API doit être activée. Dans le
terminal du routeur, en remplaçant l'adresse par celle de votre réseau :

```
/ip service set api disabled=no address=192.168.88.0/24
```

La connexion à l'API (port 8728) n'est pas chiffrée : ne l'ouvrez jamais sur Internet. Il faut
RouterOS 6.43 ou plus. L'application est utilisée avec RouterOS 7.24 ; les autres versions n'ont pas été testées.

**2. Ouvrez Guichet WiFi** et choisissez le nom et le mot de passe qui protégeront l'application.

**3. Ajoutez le routeur** avec son adresse et un compte qui a accès à l'API.

**4. Créez un profil** (durée, débit, prix). Si un message propose d'activer le contrôle des
expirations, acceptez : sans lui, les tickets expirés ne sont pas bloqués.

**5. Créez un seul ticket** et essayez-le avec un téléphone avant de lancer un gros lot.

Pour utiliser l'application du PC depuis un téléphone du même réseau, activez l'accès dans
**Paramètres**. Cette connexion n'est pas chiffrée : évitez le Wi-Fi des clients.

## Venir de Mikhmon

Les deux programmes peuvent servir en même temps. Pour reprendre vos données, sous Linux ou Windows :

```bash
mikrotik-tickets importer <dossier mikhmon>           # routeurs et profils
mikrotik-tickets importer-ventes <fichier.csv> <nom>  # historique des ventes
```

Sous Windows, remplacez `mikrotik-tickets` par `.\mikrotik-tickets-windows-x86_64.exe`, dans un
terminal ouvert dans le dossier du fichier.

## Mot de passe oublié

- **Linux :** `mikrotik-tickets mot-de-passe`
- **Windows :** `.\mikrotik-tickets-windows-x86_64.exe mot-de-passe`
- **Android :** dans les réglages du téléphone, effacez les données de l'application, puis restaurez
  une sauvegarde. Sans sauvegarde, il faudra ajouter à nouveau vos routeurs.

Le nom d'utilisateur est `admin`, sauf si vous en avez choisi un autre.

## Données et sauvegarde

Tout reste sur votre appareil, dans un seul fichier :

- Linux : `~/.local/share/mikrotik-tickets/donnees.db`
- Windows : `%LOCALAPPDATA%\mikrotik-tickets\donnees.db`

**Paramètres → Sauvegarder** crée une copie des routeurs, profils et modèles, sans les ventes. Pour
tout garder, fermez l'application et copiez le fichier `donnees.db`.

**Ne partagez ni ce fichier ni la sauvegarde :** ils contiennent les mots de passe des routeurs en
clair, car l'application doit les envoyer au routeur.

## Bon à savoir

- À la première connexion d'un client, un script du routeur (`on-login`) écrit la date d'expiration
  dans le commentaire du ticket et enregistre la vente.
- Un autre script bloque les tickets expirés toutes les 5 minutes, sans les supprimer.
- Certains routeurs mettent environ 30 s à renvoyer un script `on-login` : l'application en garde une
  copie. Après une modification dans Winbox, utilisez « Relire sur le routeur ».
- Sous Linux, l'application reste active après la fermeture de la fenêtre. Pour l'arrêter :
  `pkill -f bin/mikrotik-tickets`.
- `mikrotik-tickets --aide` affiche toutes les commandes.

## Participer

Un problème ou une idée ? Ouvrez une [issue](https://github.com/soo-rich/mikrotik-tickets/issues) en
indiquant votre système, la version de l'application et celle de RouterOS. N'y mettez jamais de mot de
passe, de sauvegarde ni de fichier `donnees.db`.

Pour modifier le code, installez [Rust](https://rustup.rs). Un faux routeur permet d'essayer sans risque :

```bash
cargo run --example faux_routeur                 # terminal 1
cargo run -- --base essai.db --port 8091         # terminal 2
```

Ouvrez http://localhost:8091 et ajoutez le routeur `127.0.0.1:18728`, utilisateur `admin`, mot de
passe `test`. Avant de proposer une modification :

```bash
cargo test
cargo clippy --workspace --all-targets -- -D warnings
```

### Le code

| Dossier | Contenu |
|---|---|
| `src/` | Tickets, profils, API du routeur (`routeros.rs`), base SQLite (`base.rs`) |
| `src/web/` | Pages et actions. La macro `page!` relie une structure Rust à ses deux dessins. |
| `templates/bureau/`, `templates/mobile/` | Dessin pour PC et pour téléphone ; `commun/` contient les morceaux partagés |
| `static/` | Styles, polices et JavaScript |
| `android/` | Application Android : le même programme Rust, affiché par un petit écran Java |

Pour découvrir le code : `codes.rs` → `duree.rs` → `routeros.rs` → `hotspot.rs` →
`preferences.rs` → `base.rs` → `web/`.

<details>
<summary>Exercices pour apprendre Rust avec ce projet</summary>

1. `codes.rs` : ajouter un style « majuscules et minuscules », avec son test.
2. `duree.rs` : afficher « 1 h 30 » à la place de « 1 heure 30 min ».
3. `preferences.rs` et `tickets.css` : ajouter une cinquième couleur de ticket.
4. `web/ventes.rs` : ajouter le total par année.
5. Ajouter une page qui liste les appareils (`/ip/hotspot/host`).

</details>

<details>
<summary>Fabriquer l'APK et publier une version</summary>

**APK :** `android/construire.sh`. Il faut rustup, Java 17 ou plus, et le SDK Android avec un NDK 28 ou plus.

**Publier :** GitHub Actions (`.github/workflows/publier.yml`) teste et fabrique les trois programmes
à chaque envoi sur `main`. Pour les mettre dans Releases :

1. Changez `version` dans `Cargo.toml`, lancez `cargo build`, puis enregistrez `Cargo.toml` et `Cargo.lock` dans Git.
2. Envoyez une étiquette du même numéro : `git tag v0.3.0 && git push origin main v0.3.0`.

Dans votre propre copie du projet, ajoutez d'abord votre clé de signature dans **Settings → Secrets and
variables → Actions** : `ANDROID_CLE` (le résultat de `base64 -w0 cle.p12`) et
`ANDROID_CLE_MOT_DE_PASSE`. Gardez une copie de cette clé : sans elle, Android refuse les mises à jour.

</details>

## Licence

Guichet WiFi est distribué sous [licence MIT](LICENSE) : vous pouvez l'utiliser, le modifier et le
redistribuer, même pour vendre, en gardant cette licence avec le programme.

Les scripts installés sur le routeur viennent de [Mikhmon](https://laksa19.github.io), de Laksamadi
Guko, également sous licence MIT.

Les polices Inter, Bricolage Grotesque et IBM Plex Mono sont sous licence OFL
(voir `static/polices/LICENCES.txt`).

Projet indépendant, sans lien avec MikroTik. MikroTik et RouterOS sont des marques de leur propriétaire.
