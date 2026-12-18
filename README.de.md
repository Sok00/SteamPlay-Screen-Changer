<p align="center">
  <img src="assets/generated/icon-256.png" width="112" alt="Icon von SteamPlay Screen Changer">
</p>

<h1 align="center">SteamPlay Screen Changer</h1>

<p align="center">
  Automatische Auflösung für <b>Steam Remote Play</b>: Dein Windows-PC wechselt während des Streams auf die Auflösung deines <b>Steam Deck</b>, Laptops oder Fernsehers und danach zurück. Keine schwarzen Balken, kein Umstellen von Hand.
</p>

<p align="center">
  <img alt="Status: Beta" src="https://img.shields.io/badge/Status-Beta-8249ff">
  <a href="https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest"><img alt="Neueste Version" src="https://img.shields.io/github/v/release/Sok00/SteamPlay-Screen-Changer?label=Version"></a>
  <img alt="Windows 10 und 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-B7410E?logo=rust&logoColor=white">
  <a href="LICENSE"><img alt="Lizenz GPL-3.0-or-later" src="https://img.shields.io/badge/Lizenz-GPL--3.0--or--later-blue"></a>
</p>

<p align="center">
  <a href="https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest"><img src="docs/download-de.svg" width="300" alt="Für Windows herunterladen (neueste Version)"></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Deutsch</b> · <a href="https://sok00.github.io/SteamPlay-Screen-Changer/de.html">Webseite</a>
</p>

<p align="center">
  <img src="docs/screenshots/device1-de.png" width="760" alt="Geräteeinstellungen für ein Steam Deck, Auflösung „Wie das Gerät“">
</p>

> [!NOTE]
> **Beta.** Das Programm funktioniert, ist aber neu und erst auf wenigen Systemen getestet. Rechne mit Fehlern. Geht etwas schief, kommt die alte Anzeige zurück, wenn der Stream endet, beim Beenden oder beim nächsten Start. Probleme meldest du am besten unter [Issues](https://github.com/Sok00/SteamPlay-Screen-Changer/issues), gern mit der Logdatei.

## Download

Die Dateien gibt es in der [neuesten Version](https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest):

| Datei | Was es ist |
|---|---|
| `SteamPlay-Screen-Changer-<Version>-Setup.exe` | Installer mit Startmenü-Eintrag, wahlweise Autostart, und Deinstallation |
| `SteamPlay-Screen-Changer-<Version>-Portable.zip` | Das Programm ohne Installer: entpacken und starten |
| Source code (zip / tar.gz) | Den Quellcode hängt GitHub an jede Version an |
| `SHA256SUMS.txt` | Prüfsummen der Dateien oben |

Der Installer richtet das Programm standardmäßig für alle Benutzer unter `Programme` ein und fragt dafür nach Adminrechten. Auf der ersten Seite kannst du stattdessen „Nur für mich“ wählen, dann braucht er keine. Das Programm selbst läuft immer ohne Adminrechte. Auf einem deutschen Windows ist die Oberfläche deutsch, sonst englisch.

## Was es macht

Steam Remote Play überträgt, was dein PC anzeigt. Läuft der PC mit 2560 × 1440 und das Steam Deck zeigt 1280 × 800, wird das Bild verkleinert, und es entstehen schwarze Balken. SteamPlay Screen Changer erkennt den Stream und stellt die Anzeige um, solange er läuft.

Für jedes Gerät (zum Beispiel `steamdeck`) legst du ein Profil an und wählst einen von zwei Modi:

| Modus | Während des Streams | Dein Monitor |
|---|---|---|
| **Auflösung ändern** | Der gewählte Monitor wechselt auf die Auflösung des Profils, z. B. 1280 × 800 bei 60 Hz | wird umgestellt |
| **Virtueller Bildschirm** | Ein zusätzlicher Bildschirm, den es nur im Computer gibt, wird Hauptbildschirm, und Spiele starten dort. Ein Vorschaufenster zeigt ihn auf deinem echten Monitor. | bleibt, wie er ist |

Außerdem:

- **Wie das Gerät**: Die Auflösung folgt dem, was das Gerät gerade ausgibt. Ein Steam Deck in der Hand meldet 1280 × 800, am Fernseher vielleicht 1920 × 1080. Steckst du es mitten im Stream um, zieht die Auflösung nach.
- **Spielprofile**: Ein einzelnes Spiel kann eigene Einstellungen bekommen. Sie haben Vorrang vor dem Geräteprofil.
- **Programmprofile**: Geht auch ohne Remote Play. Du fügst ein beliebiges Programm über den Dateinamen seiner .exe hinzu (etwa `obs64.exe`), und solange es läuft, bekommt der Monitor eine eigene Auflösung und Bildwiederholrate, zum Beispiel 60 Hz, während du auf Twitch streamst. Stattdessen kann ein Programm auch einen virtuellen Bildschirm bekommen. Änderungen an einem Programmprofil gelten erst nach **Speichern**, vorher kannst du sie 20 Sekunden lang testen. Wird das Programm beendet, kommt die alte Anzeige zurück. In den Einstellungen legst du fest, was gilt, wenn ein Remote-Play-Stream und ein Programm gleichzeitig laufen (Standard: Steam), und welches Programm gewinnt, wenn mehrere laufen (Reihenfolge der Liste, zuerst oder zuletzt gestartet).
- **Sicher zurück**: Die alte Anzeige kommt zurück, wenn der Stream endet, wenn du das Programm beendest und beim nächsten Start nach einem Absturz. Im Modus „Auflösung ändern“ wird nichts dauerhaft gespeichert, also hilft notfalls auch ein Neustart von Windows.
- **Feste normale Auflösung**: Beim ersten Start merkt sich das Programm deine normale Auflösung und Bildrate. Nach jedem Stream kehrt der Monitor genau dahin zurück, auch wenn sich die Auflösung während des Streams geändert hat, etwa weil du den Bildschirm eingeschaltet hast. Ändern kannst du das unter Einstellungen. Mit „Automatisch“ kommt stattdessen die Auflösung zurück, die vor dem Stream eingestellt war.
- **Testen**: Ein Profil lässt sich 20 Sekunden lang ausprobieren. Danach stellt das Programm selbst zurück.
- **Updates**: Das Programm sieht einmal am Tag bei GitHub nach neuen Versionen, und installiert sie von selbst (das wählst du auf dem Willkommensbildschirm, Standard ist an). Schaltest du das ab, sagt es dir Bescheid und installiert auf Wunsch mit einem Klick. Während eines Streams wird nie aktualisiert. Es verbindet sich nur per HTTPS mit GitHub und zeigt beim Laden die Download-Adresse an. Installiert wird nur, wenn die Prüfsummenliste die Signatur des Projekts trägt und die Datei dazu passt. Die Portable-Version tauscht ihre Programmdatei auf dem gleichen Weg. „Selbst herunterladen“ öffnet stattdessen die Release-Seite. Eine neue Version und ein fertiges Update meldet das Programm per Windows-Benachrichtigung, mit einem grünen Punkt am Tray-Symbol und mit einem Hinweis im Fenster; jedes davon lässt sich in den Einstellungen abschalten.
- **Läuft im Hintergrund**: Schließt du das Fenster, bleibt das Programm im Infobereich. Rechtsklick auf das Symbol zeigt Pause, Wiederherstellen und Beenden. „Beenden (stellt die Anzeige wieder her)“ setzt die Anzeige vorher zurück, das schlichte „Beenden“ lässt sie, wie sie ist.
- **Hilfe eingebaut**: Willkommensbildschirm, Einrichtungs-Assistent in vier Schritten, (i)-Erklärungen neben den Einstellungen und eine Hilfe-Seite.

## Erste Schritte

1. Programm installieren und starten. Beim ersten Start öffnet sich der Einrichtungs-Assistent.
2. Gerät wählen. Geräte, zu denen Steam schon gestreamt hat, tauchen von selbst auf. Der Name muss so lauten wie in Steam, z. B. `steamdeck`.
3. Modus und Auflösung wählen. Für ein Steam Deck ist „Wie das Gerät“ am einfachsten.
4. Am Gerät ein Spiel über Steam Remote Play starten. Etwa zwei Sekunden später läuft dein PC in der neuen Auflösung.

<p align="center">
  <img src="docs/screenshots/welcome-de.png" width="380" alt="Willkommensbildschirm">
  <img src="docs/screenshots/help-de.png" width="380" alt="Hilfe-Seite">
</p>

<p align="center">
  <img src="docs/screenshots/program-de.png" width="760" alt="Programmprofil für obs64.exe mit 1920 × 1080 und 60 Hz">
</p>

## Virtueller Bildschirm

Für den Modus „Virtueller Bildschirm“ gibt es zwei Quellen:

1. **Parsec VDD**: Der Bildschirm existiert nur während des Streams. Dafür muss der [Parsec Virtual Display Driver](https://github.com/nomi-san/parsec-vdd) separat installiert sein. Der Treiber ist Freeware von Parsec, nicht quelloffen und kein Teil dieses Programms. Das Programm spricht ihn nur über seine Geräteschnittstelle an. Stürzt das Programm ab, entfernt der Treiber den virtuellen Bildschirm von selbst. Fehlt eine Auflösung, trägt „Im Treiber eintragen“ sie ein (fragt nach Adminrechten).
2. **Vorhandener Bildschirm**: ein Bildschirm, der schon da ist, etwa vom quelloffenen [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) (MIT) oder von einem HDMI-Dummy-Stecker. Er wird für den Stream eingeschaltet, danach kommt die alte Anordnung zurück.

Optionen pro Profil:

- **Zum Hauptbildschirm machen** (empfohlen): Windows öffnet neue Spiele dort, und sie landen so im Stream.
- **Spielfenster dorthin verschieben**: Das Fenster, das Steam für das Spiel meldet, wandert auf den virtuellen Bildschirm.
- **Vorschaufenster beim Stream öffnen**: zeigt den virtuellen Bildschirm in einem Fenster auf deinem echten Monitor. Fährst du mit der Maus darüber, erscheinen „Im Vordergrund“, „50 %“ und „100 %“. Rechtsklick oder Doppelklick schaltet „Im Vordergrund“ ebenfalls um. Die Bildrate der Vorschau unter Einstellungen gilt nur für dieses Fenster, nicht für den Stream.
- **Strg + Alt + Umschalt + V** schiebt das aktive Fenster auf den virtuellen Bildschirm.

**Bereithalten (Einstellungen → Virtueller Bildschirm → „Beim Start anlegen“)**, standardmäßig aus: Das Programm legt beim Start einen virtuellen Bildschirm mit Parsec VDD an und entfernt ihn beim Beenden. Profile mit der Quelle Parsec nutzen dann diesen Bildschirm, statt erst beim Stream einen anzulegen. Das hilft bei Spielen, die Steam kurz vor der Streamerkennung startet: Sie finden den virtuellen Bildschirm schon vor. Mit „Hauptbildschirm, wenn der Monitor aus ist“ (standardmäßig an) wird der virtuelle Bildschirm etwa 4 Sekunden nach dem Ausschalten deines Monitors zum Hauptbildschirm, Spiele starten also gleich dort. Schaltest du den Monitor ein, bekommt er seine Rolle zurück. Maus und neue Fenster können auf den unsichtbaren Bildschirm wandern, die Vorschau zeigt, was dort ist.

Sobald es einen virtuellen Bildschirm gibt, öffnet und schließt der Knopf **Vorschau** in der Statuskarte (oben links) das Vorschaufenster, mit oder ohne Stream.

<p align="center">
  <img src="docs/screenshots/device2-de.png" width="760" alt="Geräteprofil im Modus „Virtueller Bildschirm“">
</p>

## So wird der Stream erkannt

Das Programm liest die Steam-Logdateien (`Steam\logs\streaming_log.txt` und `remote_connections.txt`) und prüft den Streaming-Port (UDP 27031). Es achtet auf diese Zeilen:

- Start: `Streaming started to <Gerät> at <IP>`
- Spiel: `Game: <Name> (<AppID>)` oder `Adding process … for gameID …`
- Ausgabegröße des Geräts: `CLIENT: Video size: …, output size: 1280x800`
- Ende: Der Streaming-Port schließt, der Videostream steht länger als 8 Sekunden auf `NONE`, oder Steam wird beendet.

Steam startet den Stream gleichzeitig mit dem Spiel. Die Umstellung passiert deshalb etwa zwei Sekunden nach dem Spielstart, aber bevor das Spielfenster erscheint.

Einstellungen und Protokoll liegen in `%APPDATA%\SteamPlay Screen Changer` (`config.json`, `log.txt` und, solange eine Änderung aktiv ist, `restore_state.json`).

## Selbst bauen

Voraussetzungen: [Rust](https://rustup.rs) (stable) und die Visual Studio Build Tools mit dem C++-Workload.

```powershell
cargo build --release
# Ergebnis: target\release\SteamPlayScreenChanger.exe
cargo test
```

Die `.exe` braucht keine weiteren Dateien. Für Installer und Portable-ZIP brauchst du zusätzlich [Inno Setup 6](https://jrsoftware.org/isinfo.php) und Python 3:

```powershell
powershell -File tools\build-release.ps1
# Ergebnis: dist\  (Setup.exe, Portable.zip, SHA256SUMS.txt)
```

Das Skript erzeugt auch `THIRD-PARTY-LICENSES.txt` neu und prüft, dass kein Pfad aus deinem Benutzerordner in der `.exe` landet.

Die Icons sind SVG-Dateien in `assets/` (`icon.svg`, `icon-small.svg` für 16 bis 32 px, `setup.svg`). Nach einer Änderung erzeugt dieser Befehl `.ico`, Tray- und Installerbilder neu:

```powershell
cargo run --release --manifest-path tools/icongen/Cargo.toml
```

| Pfad | Inhalt |
|---|---|
| `src/` | Das Programm (Rust, egui) |
| `assets/` | Icon-Vorlagen und erzeugte Bilder |
| `installer/` | Inno-Setup-Skript und die Anleitung für das Portable-ZIP |
| `tools/` | Release-Skript, Lizenz-Sammler, Icon-Generator |
| `docs/` | Webseite und Screenshots |

## Häufige Fragen

<details>
<summary><b>Warum zeigt Steam Remote Play auf dem Steam Deck schwarze Balken oder ein unscharfes Bild?</b></summary>

Remote Play streamt den Desktop deines PCs in dessen Auflösung. Ein PC mit 2560 × 1440 (16:9) oder 3440 × 1440 (21:9) passt nicht auf den 1280 × 800 großen Bildschirm (16:10) des Steam Deck. Das Bild wird verkleinert, und schwarze Balken erscheinen. Abhilfe: Der PC läuft während des Streams in der Auflösung des Geräts. SteamPlay Screen Changer stellt das beim Streamstart selbst um und danach wieder zurück.
</details>

<details>
<summary><b>Kann Windows die Auflösung automatisch ändern, wenn ein Steam-Remote-Play-Stream startet?</b></summary>

Windows und Steam haben dafür keine Einstellung. SteamPlay Screen Changer ergänzt sie: Es liest die Protokolldateien von Steam, erkennt, zu welchem Gerät gestreamt wird, und wendet etwa zwei Sekunden nach dem Spielstart das passende Profil an.
</details>

<details>
<summary><b>Funktioniert es, wenn das Steam Deck am Fernseher hängt?</b></summary>

Ja. Mit „Wie das Gerät“ folgt der PC dem, was das Gerät ausgibt: 1280 × 800 in der Hand, am Fernseher dessen Auflösung, etwa 1920 × 1080. Steckst du das Deck während des Streams an oder ab, zieht die Auflösung nach.
</details>

<details>
<summary><b>Kann ich in einer anderen Auflösung streamen, ohne meinen Monitor umzustellen?</b></summary>

Ja, mit dem Modus „Virtueller Bildschirm“. Er fügt einen Bildschirm hinzu, den es nur im Computer gibt (mit dem kostenlosen Treiber Parsec VDD, einem anderen virtuellen Treiber oder einem HDMI-Dummy-Stecker). Spiele öffnen dort und werden gestreamt, dein Monitor bleibt, wie er ist, und ein Vorschaufenster zeigt den Stream.
</details>

<details>
<summary><b>Virtueller Bildschirm: Warum ist der Stream schwarz, sobald das Spiel die 3D-Welt lädt?</b></summary>

Meist läuft das Spiel im exklusiven Vollbild. Steam startet es kurz bevor der Stream erkannt wird, also öffnet es auf deinem echten Monitor, bevor es den virtuellen Bildschirm gibt. Das Programm verschiebt das Fenster danach, aber das Spiel zeichnet weiter für den alten Bildschirm, und sobald es die 3D-Welt lädt, bleibt der Stream schwarz. Stell im Spiel „Randloses Fenster“ ein (manchmal „Vollbild im Fenster“). Oder schalte unter Einstellungen → Virtueller Bildschirm „Beim Start anlegen“ ein (ab 0.1.5): Dann gibt es den Bildschirm schon, bevor das Spiel startet, und bei ausgeschaltetem Monitor ist er Hauptbildschirm. Oder starte erst den Stream, etwa den Desktop oder Big Picture, und dann das Spiel.
</details>

<details>
<summary><b>Virtueller Bildschirm: Warum wechselt mein echter Monitor trotzdem die Auflösung?</b></summary>

Das macht das Spiel, nicht dieses Programm. Im exklusiven Vollbild stellt ein Spiel die Auflösung des Bildschirms um, auf dem es startet, und das ist dein Monitor, wenn es den virtuellen Bildschirm noch nicht gab. Die Windows-Taste holt die alte Auflösung zurück, weil das Spiel dann den Vollbildmodus verlässt. Abhilfe wie oben: „Randloses Fenster“ im Spiel oder das Spiel erst nach dem Streamstart starten. Im Protokoll siehst du, dass das Programm deinen Monitor nicht angefasst hat.
</details>

<details>
<summary><b>Warum sehe ich das Vorschaufenster nicht?</b></summary>

Ist dein Monitor beim Streamstart ausgeschaltet, meldet Windows ihn nicht, und die Vorschau öffnet zuerst auf dem virtuellen Bildschirm. Ab Version 0.1.5 wandert sie auf den Monitor, sobald er wieder an ist. Sonst prüfe, ob im Profil „Vorschaufenster beim Stream öffnen“ an ist, oder öffne sie über das Tray-Menü.
</details>

<details>
<summary><b>Warum gibt es zwei virtuelle Bildschirme?</b></summary>

Den zweiten legt meist ein anderes Programm an, zum Beispiel „ParsecVDisplay“ oder Parsec selbst. SteamPlay Screen Changer braucht nur den Treiber Parsec VDD und legt seinen Bildschirm selbst an und entfernt ihn wieder. Beende das andere Programm, wenn du es nicht brauchst, sonst verschiebt sein Bildschirm die Anordnung.
</details>

<details>
<summary><b>Was passiert nach dem Stream mit meiner Auflösung, oder wenn das Programm abstürzt?</b></summary>

Deine normale Auflösung kommt zurück, wenn der Stream endet, beim Beenden und beim nächsten Start nach einem Absturz. Auflösung und Bildrate werden beim ersten Start erkannt und lassen sich in den Einstellungen ändern. Die Änderung wird nie dauerhaft gespeichert, also hilft auch ein Neustart von Windows.
</details>

<details>
<summary><b>Verändert es Steam oder Spiele, und braucht es Adminrechte?</b></summary>

Nein. Es liest nur die Protokolldateien von Steam und ändert Windows-Anzeigeeinstellungen. Nichts wird in Steam oder Spiele eingeschleust, zum Ausführen braucht es keine Adminrechte, und es sendet keine Daten über dich. Der einzige Netzwerkzugriff ist die Update-Prüfung bei GitHub, die du in den Einstellungen abschalten kannst.
</details>

<details>
<summary><b>Funktioniert es mit Moonlight, Sunshine oder Parsec-Streaming?</b></summary>

Nein. Es erkennt nur Streams von Steam Remote Play, weil es die Protokolldateien von Steam auswertet. Programmprofile funktionieren aber mit jedem Streaming-Programm: Trag dessen .exe ein (zum Beispiel `sunshine.exe`), dann gelten die Einstellungen, solange es läuft.
</details>

<details>
<summary><b>Kann es meinen Monitor auf 60 Hz stellen, während ich mit OBS streame?</b></summary>

Ja. Unter „Programme“ `obs64.exe` hinzufügen, Auflösung und 60 Hz wählen. Sobald OBS startet, stellt der Monitor um. Wird OBS beendet, kommen die alte Auflösung und Bildwiederholrate zurück. Das geht mit jedem Programm, nicht nur beim Streamen.
</details>

## Unterstützen

Das Programm ist kostenlos. Wenn es dir hilft, kannst du mir [einen Kaffee spendieren](https://buymeacoffee.com/sok00). In der App steht derselbe Link in den Einstellungen und als kleine Tasse neben „Hilfe“. Einmal, drei Tage nach dem ersten Start, fragt sie danach.

## Lizenz

SteamPlay Screen Changer ist freie Software unter der **GNU General Public License, Version 3 oder (nach deiner Wahl) jeder späteren Version**, ohne jede Gewährleistung. Den Lizenztext findest du in [`LICENSE`](LICENSE).

Alle mitgelieferten Rust-Bibliotheken stehen unter GPL-3.0-kompatiblen Lizenzen (MIT, Apache-2.0, BSD, Zlib, ISC, BSL-1.0, Unicode-3.0 und weitere). Die in egui eingebetteten Schriften stehen unter der SIL Open Font License 1.1 und der Ubuntu Font Licence 1.0. Die vollständige Liste mit allen Lizenztexten steht in [`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt).

Die Beschreibung der Parsec-VDD-Geräteschnittstelle stammt aus dem MIT-lizenzierten Projekt [nomi-san/parsec-vdd](https://github.com/nomi-san/parsec-vdd). Von dort wurde kein Code übernommen, die Ansteuerung ist eigenständig in Rust geschrieben.
