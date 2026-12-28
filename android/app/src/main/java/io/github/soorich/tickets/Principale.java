package io.github.soorich.tickets;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.KeyguardManager;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.print.PrintAttributes;
import android.print.PrintManager;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.CookieManager;
import android.webkit.JavascriptInterface;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;

/** Lance le programme Rust dans le téléphone et affiche ses pages. */
public class Principale extends Activity {
    private static final int ENREGISTRER = 1;
    private static final int CHOISIR = 2;
    private static final int DEVERROUILLER = 3;

    static {
        System.loadLibrary("tickets_android");
    }

    /** Écrit en Rust : android/natif/src/lib.rs. Renvoie le port du serveur. */
    private static native int demarrer(String base);

    /** Écrit en Rust. Renvoie le jeton, valable 5 minutes, qui permet de changer le mot de passe. */
    private static native String autoriserNouveauMotDePasse();

    private WebView page;
    private String adresse;
    private String aTelecharger;
    private ValueCallback<Uri[]> fichierAttendu;

    @Override
    @SuppressLint({"SetJavaScriptEnabled", "AddJavascriptInterface"})
    protected void onCreate(Bundle etat) {
        super.onCreate(etat);
        try {
            adresse = "http://localhost:" + demarrer(new File(getFilesDir(), "donnees.db").getPath());
        } catch (IllegalStateException e) {
            TextView texte = new TextView(this);
            texte.setPadding(48, 160, 48, 48);
            texte.setText("L'application n'a pas pu démarrer.\n\n" + e.getMessage());
            setContentView(texte);
            return;
        }

        page = new WebView(this);
        page.getSettings().setJavaScriptEnabled(true);
        page.getSettings().setAllowFileAccess(false);
        page.getSettings().setAllowContentAccess(false);
        page.addJavascriptInterface(new Pont(), "AppAndroid");
        page.setWebChromeClient(new WebChromeClient() {
            /** Bouton « Restaurer » : laisse choisir le fichier de sauvegarde. */
            @Override
            public boolean onShowFileChooser(
                    WebView vue, ValueCallback<Uri[]> reponse, FileChooserParams parametres) {
                if (fichierAttendu != null) fichierAttendu.onReceiveValue(null);
                fichierAttendu = reponse;
                // Certains téléphones ne reconnaissent pas le type des fichiers .json.
                ouvrir(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), CHOISIR);
                return true;
            }
        });
        page.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView vue, WebResourceRequest demande) {
                if (demande.getUrl().toString().startsWith(adresse + "/")) return false;
                // Un site extérieur ne doit jamais s'ouvrir dans l'appli.
                ouvrir(new Intent(Intent.ACTION_VIEW, demande.getUrl()), -1);
                return true;
            }
        });
        page.setDownloadListener((url, agent, disposition, type, taille) -> {
            aTelecharger = url;
            // « text/csv; charset=utf-8 » devient « text/csv ».
            String genre = type.split(";")[0].trim();
            Intent choix = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType(genre)
                    .putExtra(Intent.EXTRA_TITLE, URLUtil.guessFileName(url, disposition, genre));
            ouvrir(choix, ENREGISTRER);
        });

        FrameLayout cadre = new FrameLayout(this);
        cadre.setBackgroundColor(getColor(R.color.vert));
        cadre.addView(page);
        cadre.setOnApplyWindowInsetsListener(Principale::eviterLesBarres);
        setContentView(cadre);
        page.loadUrl(adresse + "/");
    }

    /** Depuis Android 15, l'appli occupe tout l'écran : on laisse la place des barres et du clavier. */
    private static WindowInsets eviterLesBarres(View vue, WindowInsets marges) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return vue.onApplyWindowInsets(marges);
        Insets m = marges.getInsets(WindowInsets.Type.systemBars()
                | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
        vue.setPadding(m.left, m.top, m.right, m.bottom);
        return WindowInsets.CONSUMED;
    }

    private void ouvrir(Intent intention, int code) {
        try {
            startActivityForResult(intention, code);
        } catch (ActivityNotFoundException e) {
            message("Aucune application ne peut faire cela sur ce téléphone.");
            if (code == CHOISIR) rendreFichier(null);
        }
    }

    /** La page attend toujours une réponse, même si rien n'a été choisi. */
    private void rendreFichier(Uri fichier) {
        if (fichierAttendu == null) return;
        fichierAttendu.onReceiveValue(fichier == null ? null : new Uri[] {fichier});
        fichierAttendu = null;
    }

    private void message(String texte) {
        Toast.makeText(this, texte, Toast.LENGTH_LONG).show();
    }

    @Override
    protected void onActivityResult(int code, int resultat, Intent donnees) {
        super.onActivityResult(code, resultat, donnees);
        if (code == DEVERROUILLER) {
            if (resultat == RESULT_OK && page != null) {
                page.loadUrl(adresse + "/nouveau-mot-de-passe?jeton=" + autoriserNouveauMotDePasse());
            }
            return;
        }
        if (code == CHOISIR) {
            rendreFichier(resultat == RESULT_OK && donnees != null ? donnees.getData() : null);
            return;
        }
        if (code != ENREGISTRER || resultat != RESULT_OK || donnees == null || aTelecharger == null) return;
        String url = aTelecharger;
        Uri destination = donnees.getData();
        new Thread(() -> {
            String texte;
            try {
                copier(url, destination);
                texte = "Fichier enregistré.";
            } catch (IOException e) {
                texte = "Enregistrement impossible : " + e.getMessage();
            }
            String fin = texte;
            runOnUiThread(() -> message(fin));
        }).start();
    }

    private void copier(String url, Uri destination) throws IOException {
        HttpURLConnection connexion = (HttpURLConnection) new URL(url).openConnection();
        try {
            connexion.setInstanceFollowRedirects(false);
            connexion.setRequestProperty("Cookie", CookieManager.getInstance().getCookie(url));
            if (connexion.getResponseCode() != 200) throw new IOException("reconnectez-vous puis réessayez");
            try (InputStream entree = connexion.getInputStream();
                    OutputStream sortie = getContentResolver().openOutputStream(destination, "wt")) {
                if (sortie == null) throw new IOException("fichier inaccessible");
                byte[] bloc = new byte[8192];
                for (int n; (n = entree.read(bloc)) > 0; ) sortie.write(bloc, 0, n);
            }
        } finally {
            connexion.disconnect();
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (page != null && page.canGoBack()) page.goBack();
        else super.onBackPressed();
    }

    @Override
    protected void onDestroy() {
        if (page != null) page.destroy();
        super.onDestroy();
    }

    /** Ce que les pages peuvent demander à l'appli (voir static/app.js). */
    private class Pont {
        /** Vérifie que c'est bien le propriétaire du téléphone, puis propose un nouveau mot de passe. */
        @JavascriptInterface
        @SuppressWarnings("deprecation") // la méthode récente n'existe pas avant Android 11
        public void motDePasseOublie() {
            runOnUiThread(() -> {
                Intent question = getSystemService(KeyguardManager.class).createConfirmDeviceCredentialIntent(
                        getString(R.string.nom), "Confirmez que ce téléphone est à vous pour changer le mot de passe.");
                if (question == null) {
                    message("Ajoutez d'abord un code de verrouillage à ce téléphone.");
                } else {
                    ouvrir(question, DEVERROUILLER);
                }
            });
        }

        /** Envoie le code au client par WhatsApp, SMS... */
        @JavascriptInterface
        public void partager(String texte) {
            Intent envoi = new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, texte);
            runOnUiThread(() -> ouvrir(Intent.createChooser(envoi, null), -1));
        }

        @JavascriptInterface
        public void imprimer() {
            runOnUiThread(() -> getSystemService(PrintManager.class).print(
                    "Tickets",
                    page.createPrintDocumentAdapter("Tickets"),
                    new PrintAttributes.Builder().setMediaSize(PrintAttributes.MediaSize.ISO_A4).build()));
        }
    }
}
