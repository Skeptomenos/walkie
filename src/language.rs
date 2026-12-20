use std::{io, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Language {
    #[default]
    German,
    English,
}

impl Language {
    fn path() -> Option<PathBuf> {
        Some(std::env::home_dir()?.join("Library/Application Support/Walkie/language"))
    }

    pub fn load() -> Self {
        match Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .as_deref()
        {
            Some("en") => Self::English,
            _ => Self::German,
        }
    }

    pub fn save(self) -> io::Result<()> {
        if cfg!(test) || std::env::args().skip(1).any(|a| a.starts_with("--")) {
            return Ok(());
        }
        let path = Self::path().ok_or_else(|| io::Error::other("HOME"))?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, if self == Self::English { "en" } else { "de" })
    }

    // Only app-owned strings go through this catalogue. Never translate
    // transcripts, project names, session titles, paths or saved identifiers.
    pub fn text(self, key: &str) -> &str {
        if self == Self::German {
            return match key {
                "No speech detected" => "Keine Sprache erkannt",
                "Invalid Hex output" => "Ungültige Hex-Antwort",
                "OpenCode request failed" => "OpenCode-Anfrage fehlgeschlagen",
                "Invalid OpenCode response" => "Ungültige OpenCode-Antwort",
                "Cannot verify personal project" => "Privates Projekt nicht verifiziert",
                "Session discovery failed" => "Sitzungssuche fehlgeschlagen",
                "Cannot read personal workspace" => "Privater Arbeitsbereich nicht lesbar",
                "Invalid OpenCode session list" => "Ungültige OpenCode-Sitzungsliste",
                "OpenCode session pagination failed" => "Weitere Sitzungen nicht abrufbar",
                "Empty message" => "Leere Nachricht",
                "Invalid WAV name" | "Invalid WAV path" => "Ungültige WAV-Datei",
                "Home unavailable" | "Home directory unavailable" => "Kein Benutzerordner",
                "Local preview cannot be sent" => "Lokale Vorschau nicht sendbar",
                "Session changed. Refresh and select it again." => {
                    "Sitzung geändert · Aktualisieren und neu wählen"
                }
                "Delivery unconfirmed. Check OpenCode before retrying." => {
                    "Versand unklar · OpenCode vor erneutem Senden prüfen"
                }
                _ => key,
            };
        }
        match key {
            "Mikrofon" => "Microphone",
            "Verlauf" => "History",
            "Kopiert" => "Copied",
            "Abbrechen" => "Cancel",
            "Lokal" => "Local",
            "USB-Lücken · Text prüfen" => "USB gaps · Review text",
            "Aufnahme gerettet · Verlauf" => "Recording recovered · History",
            "USB-Lücke überbrückt" => "USB gap padded",
            "Kein Ziel · Erst Textfeld wählen" => "No target · Select a text field first",
            "Hex nicht erreichbar · Verlauf" => "Hex unavailable · History",
            "Nur die letzten zehn behalten?" => "Keep only the last ten?",
            "Diktate" => "Dictations",
            "Noch keine Diktate" => "No dictations yet",
            "Zum Aufnehmen den Griff drücken." => "Squeeze the grip to record.",
            "Aufbewahrung · max. 10" => "Retention · max. 10",
            "1 T" => "1 d",
            "7 T" => "7 d",
            "30 T" => "30 d",
            "Ältere Diktate löschen?" => "Delete older dictations?",
            "Anwenden" => "Apply",
            "Löschen?" => "Delete?",
            "Löschen" => "Delete",
            "Anhören" => "Listen",
            "Neu transkribieren" => "Transcribe again",
            "Einfügen fehlgeschlagen" => "Paste failed",
            "Lokal · Diagnose separat bis zu 30 Tage · 20 MB" => {
                "Local · Separate diagnostics up to 30 days · 20 MB"
            }
            "Fehlermarkierung entfernen" => "Remove failure flag",
            "Neu transkribiert" => "Transcribed again",
            "Nicht transkribiert" => "Not transcribed",
            "Unterbrochen" => "Interrupted",
            "Verlauf · Speicher prüfen" => "History · Check storage",
            "Wiedergabe fehlgeschlagen" => "Playback failed",
            "Transkript eingefügt" => "Transcript inserted",
            "⌘V ausgelöst" => "⌘V posted",
            "Hex-Fehler · Verlauf prüfen" => "Hex error · Check history",
            "Einfügen ungeklärt" => "Insertion unconfirmed",
            "Einfügen …" => "Inserting …",
            "Audio gesichert" => "Audio saved",
            "Nur Text · Hex" => "Text only · Hex",
            "Kein Transkript" => "No transcript",
            "Aussetzer" => "dropouts",
            "Lokal gespeichert · Kein automatischer Versand" => {
                "Saved locally · Never sent automatically"
            }
            "Audio-Labor" => "Audio Lab",
            "Sensoren" => "Sensors",
            "Einstellungen" => "Settings",
            "Sprache" => "Language",
            "Aufnahmeanzeige" => "Recording indicator",
            "Daueraufnahme" => "Continuous",
            "Griffaufnahme" => "Grip recording",
            "Hex verarbeitet" => "Processing",
            "Eingefügt" => "Inserted",
            "Kein USB-Ton" => "No USB audio",
            "Dauerlicht" => "Steady",
            "Blinken" => "Blink",
            "Doppelblitz" => "Double flash",
            "Rückwärts" => "Reverse",
            "Pendel" => "Bounce",
            "Kurzer Impuls" => "Short pulse",
            "Muster" => "Pattern",
            "Vorschau" => "Preview",
            "In Walkie diktieren" => "Dictate into Walkie",
            "Weiter" => "Resume",
            "Helligkeit" => "Brightness",
            "Tempo" => "Speed",
            "Langsam" => "Slow",
            "Schnell" => "Fast",
            "Profil zurücksetzen" => "Reset LED profile",
            "Vorschau · Änderungen automatisch gespeichert" => {
                "Preview · Changes saved automatically"
            }
            "Lauflicht" => "Chase",
            "Alle an" => "All on",
            "Stopp" => "Stop",
            "Alles markiert" => "All selected",
            "Aktion nicht verfügbar" => "Action unavailable",
            "Zwischenablage belegt" => "Clipboard unavailable",
            "USB nicht bereit" => "USB not ready",
            "Punktmatrix" => "Dot matrix",
            "Rote Welle" => "Red wave",
            "Anzeige nicht gespeichert" => "Could not save indicator style",
            "Sprache nicht gespeichert" => "Could not save language",
            "Modus · Text" => "Mode · Text",
            "Modus · RAW" => "Mode · RAW",
            "Audio und Diagnosedaten lokal speichern" => "Save audio and diagnostics locally",
            "USB-Audio lokal speichern, ohne Hex" => "Save USB audio locally without Hex",
            "Lokal transkribieren" => "Transcribe locally",
            "Standard" => "Default",
            "Schreiben" => "Writing",
            "Frei" => "Custom",
            "Einfach" => "Single press",
            "Doppelt" => "Double press",
            "Halten" => "Hold",
            "Beim Diktieren" => "While dictating",
            "Aufnahme" => "Record",
            "Absenden" | "Senden" => "Send",
            "Rückgängig" => "Undo",
            "Einfügen" => "Paste",
            "Absatz" => "Paragraph",
            "Alles markieren" => "Select all",
            "Leerzeichen" => "Space",
            "Kopieren" => "Copy",
            "Nächstes Profil" => "Next profile",
            "Voriges Profil" => "Previous profile",
            "Unbelegt" => "Unassigned",
            "Testfeld" => "Test",
            "Test · Taste drücken" => "Test · Press a button",
            "Absenden simuliert" => "Simulated send",
            "Kopieren simuliert" => "Simulated copy",
            "Testdiktat. " => "Test dictation. ",
            "Profil" => "Profile",
            "Leeren" => "Clear",
            "Belegung" => "Assignments",
            "Zurücksetzen" => "Reset",
            "Auf Taste ablegen" => "Drop on a button",
            "Taste anklicken" => "Click a button",
            "Aktion auf Taste ziehen" => "Drag an action to a button",
            "Profil konnte nicht gespeichert werden" => "Could not save profile",
            "Zum Senden zuerst ein Ziel und ein Diktat wählen" => {
                "Select a destination and dictate first"
            }
            "Noch kein Transkript" => "No transcript yet",
            "Markieren ist nur im Testfeld verfügbar" => {
                "Selection is only available in the test area"
            }
            "Griff" => "Grip",
            "Weiß" => "White",
            "Grau" => "Gray",
            "Gitter aufsetzen" => "Reattach grille",
            "Gitter abnehmen" => "Remove grille",
            "Abdeckung aufsetzen" => "Reattach cover",
            "Abdeckung abnehmen" => "Remove cover",
            "Hex-Diktat" => "Hex dictation",
            "Halten · Hex-Standardmikrofon" => "Hold · Default Hex microphone",
            "Halten · Hex-Standardmikrofon. Für USB den echten Griff drücken." => {
                "Hold for the default Hex input. Squeeze the physical grip for USB."
            }
            "Batterietyp" => "Battery type",
            "Batterien prüfen" => "Check batteries",
            "Schätzung ohne Last · Klicken zum Ändern" => "Unloaded estimate · Click to change",
            "Batterietyp nicht gespeichert" => "Could not save battery type",
            "Unbekannt" => "Unknown",
            "USB-Pegel · Griff loslassen · Esc bricht ab" => {
                "USB level · Release grip · Esc cancels"
            }
            "USB · bereit" => "USB · ready",
            "Suche …" => "Searching …",
            "Entwurf" => "Draft",
            "Sende …" => "Sending …",
            "Letztes Transkript" => "Last transcript",
            "Verwerfen" => "Discard",
            "Ziel wählen" => "Destination",
            "USB-Griff halten" => "Hold the USB grip",
            "Griff zum Diktieren halten" => "Hold the grip to dictate",
            "Letzte Aufnahme" => "Last recording",
            "Testsignal" => "Test signal",
            "RAM an" => "RAM on",
            "RAM aus" => "RAM off",
            "Zurück" => "Back",
            "RAW deaktivieren, um ein Diktat zu puffern." => "Turn off RAW to buffer a recording.",
            "Ein Diktat mit dem USB-Griff aufnehmen." => "Record a take with the USB grip.",
            "Der Puffer ist ausgeschaltet." => "The buffer is off.",
            "Textmodus" => "Text mode",
            "Zum Mikrofon" => "Go to microphone",
            "Puffer aktivieren" => "Enable buffer",
            "Übersteuert" => "Clipping",
            "Stille" => "Silence",
            "Original bleibt unverändert" => "Original unchanged",
            "Adaptiv" => "Adaptive",
            "Manuell" => "Manual",
            "Adaptiv · max." => "Adaptive · max.",
            "Regler" => "Dial",
            "WAV sichern" => "Save WAV",
            "Original gesichert" => "Original saved",
            "Kein Benutzerordner" => "Home directory unavailable",
            "Export unvollständig · Speicher prüfen" => "Incomplete export · Check storage",
            "Hex-API nicht verfügbar" => "Hex API unavailable",
            "Labor unterbrochen" => "Audio Lab interrupted",
            "Sichere WAV …" => "Saving WAV …",
            "Vergleiche Original und Kopie …" => "Comparing original and copy …",
            "Esc · zurück" => "Esc · Back",
            "USB  /  PEGEL" => "USB  /  LEVEL",
            "Griff drücken" => "Squeeze grip",
            "A merken" => "Set A",
            "Max als Referenz A speichern und Messung B starten" => {
                "Save peak as reference A and start measurement B"
            }
            "Maximum löschen" => "Reset peak",
            "Letzte Aufnahme behalten" => "Keep last recording",
            "Ein USB-Diktat im RAM fürs Audio-Labor" => {
                "Keep one USB recording in RAM for Audio Lab"
            }
            "Original-WAV lokal speichern, ohne Transkription" => {
                "Save the original WAV locally without transcription"
            }
            "Audio, Sensorwerte und Einstellungen lokal speichern" => {
                "Save audio, sensor data and settings locally"
            }
            "An" => "On",
            "Aus" => "Off",
            "OpenCode · Persönliche Sitzungen" => "OpenCode · Personal sessions",
            "Aktualisieren" => "Refresh",
            "Walkie öffnen" => "Open Walkie",
            "Standardgröße · 766 × 560" => "Default size · 766 × 560",
            "Ausblenden" => "Hide",
            "Walkie beenden" => "Quit Walkie",
            "Walkie · Aufnahme" => "Walkie · Recording",
            "Hintergrunddiktat" => "Background dictation",
            "In ein Textfeld klicken · Griff halten und loslassen" => {
                "Click in a text field · Hold and release the grip"
            }
            "Bedienungshilfen · erlaubt" => "Accessibility · allowed",
            "Bedienungshilfen für Walkie erlauben" => "Allow Accessibility access for Walkie",
            "Erlauben …" => "Allow …",
            "Bereit" => "Ready",
            "Hintergrundentwurf" => "Background draft",
            "Textfeld oder Cursor gewechselt" => "Text field or cursor changed",
            "Kein unterstütztes Textfeld" => "No supported text field",
            "Einfügen unbestätigt · Textfeld prüfen" => {
                "Insertion unconfirmed · Check the field"
            }
            "Entwurf · Zugriff fehlt" => "Draft · Accessibility required",
            "Entwurf · Fokus gewechselt" => "Draft · Focus changed",
            "Entwurf · Feld nicht unterstützt" => "Draft · Unsupported field",
            "Entwurf · Feld nicht leer" => "Draft · Field not empty",
            "Einfügen nur in ein leeres Feld möglich" => "This editor requires an empty field",
            "Fehler · Walkie öffnen" => "Error · Open Walkie",
            "Debug · WAV + JSON lokal" => "Debug · Local WAV + JSON",
            "Vorgang unterbrochen" => "Operation interrupted",
            "Versand unklar · OpenCode vor erneutem Senden prüfen" => {
                "Delivery uncertain · Check OpenCode before retrying"
            }
            "Debug-Datei unvollständig · Speicher prüfen" => {
                "Incomplete debug file · Check storage"
            }
            "Keine Sprache erkannt" => "No speech detected",
            "Versuch 70 %." => "Try 70%.",
            "Versuch 75 %." => "Try 75%.",
            "Sprich näher ins Mikro." => "Speak closer to the microphone.",
            "WAV lokal · Signal oder Dauer prüfen" => "Local WAV · Check signal or duration",
            "WAV lokal · Esc für nächste Aufnahme" => "Local WAV · Esc for another recording",
            "WAV lokal · D sendet die Datei" => "Local WAV · D sends the file",
            "Gesendet" => "Sent",
            "Aufnahme läuft · Leertaste loslassen" => "Recording · Release Space",
            "Bitte warten · Taste danach erneut drücken" => "Please wait · Then press again",
            "Ziel gesperrt · Esc verwirft den Entwurf" => {
                "Destination locked · Esc discards the draft"
            }
            "Kein Versand · keine persönliche Session" => "Cannot send · No personal session",
            "Erst ein Diktat aufnehmen" => "Record a take first",
            "Keine Session · A aktualisiert die Liste" => "No session · A refreshes the list",
            "RAW · USB-Griff verwenden" => "RAW · Use the USB grip",
            "Genau ein EP–2350 mit Firmware 1.1.2 verbinden" => {
                "Connect one EP–2350 with firmware 1.1.2"
            }
            "Unbekanntes USB-Gerät" => "Unknown USB device",
            "USB-Anschluss belegt" => "USB port busy",
            "USB nicht verfügbar" => "USB unavailable",
            "USB-Konfiguration fehlgeschlagen" => "USB configuration failed",
            "Keine Sensordaten · USB prüfen" => "No sensor data · Check USB",
            "Audioformat nicht erkannt" => "Unknown audio format",
            "USB getrennt" => "USB disconnected",
            "Kein USB-Ton · Griff halten" => "No USB audio · Hold grip",
            "USB-Schreibfehler" => "USB write failed",
            "Keine USB-Antwort" => "No USB response",
            "USB-Datenfehler" => "USB data error",
            "Reader vom Mikrofon abgelehnt" => "Microphone rejected reader",
            "USB-Antwort zu lang" => "USB response too long",
            "USB-Aussetzer · bitte wiederholen" => "USB dropout · Please try again",
            "Zu kurz oder stumm · Regler prüfen" => "Too short or silent · Check the dial",
            "USB-Start nicht bestätigt" => "USB start unconfirmed",
            "USB-Abschluss nicht bestätigt" => "USB completion unconfirmed",
            "Abgebrochen" => "Canceled",
            "USB-Stream unterbrochen" => "USB stream interrupted",
            "USB-Puffer voll · erneut drücken" => "USB overrun · Squeeze again",
            "Mikrofon-Speicher voll · neu verbinden" => "Mic memory full · Reconnect",
            "Ungültiges Audiopaket" => "Invalid audio packet",
            "USB-Limit überschritten" => "USB limit exceeded",
            "USB-Reader belegt · neu verbinden" => "USB reader busy · Reconnect",
            "WAV konnte nicht gespeichert werden" => "Could not save WAV",
            "Temporäre Datei nicht verfügbar" => "Temporary file unavailable",
            "Hex antwortet nicht" => "Hex is not responding",
            "Hex konnte die USB-Aufnahme nicht lesen" => "Hex could not read USB recording",
            "Temporäre Aufnahme konnte nicht gelöscht werden" => {
                "Could not remove temporary recording"
            }
            "Bitte Hex starten" => "Start Hex",
            "Hex ist belegt oder das Diktat wurde abgebrochen" => {
                "Hex is busy or dictation was canceled"
            }
            "Hex konnte nicht gestartet werden" => "Could not start Hex",
            "Hex-Status unbekannt" => "Unknown Hex status",
            "Keine Antwort · Aufnahmestatus in Hex prüfen" => {
                "No response · Check recording status in Hex"
            }
            "OpenCode antwortet nicht" => "OpenCode is not responding",
            "RAW-Datei nicht verfügbar" => "RAW file unavailable",
            _ => key,
        }
    }

    pub fn message(self, message: &str) -> String {
        message
            .lines()
            .map(|line| {
                if let Some(trim) = line.strip_prefix("Keine Sprache erkannt · Regler ") {
                    format!(
                        "{} · {} {trim}",
                        self.text("Keine Sprache erkannt"),
                        self.text("Regler")
                    )
                } else {
                    self.text(line).to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
