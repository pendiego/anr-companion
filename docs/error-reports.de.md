# Fehlerberichte

**Sie sind freiwillig.** Sie bleiben aus, bis du sie einschaltest, und ohne sie funktioniert jeder Teil der App genauso.

Es gibt sie, weil die meisten Probleme nie beim Entwickler ankommen: Die App versagt auf einer Karte oder einem System, und niemand erfährt davon.

## Was in einem Bericht steht

| Was | Beispiel |
| --- | --- |
| Der Fehler | `install: folder not found: <path>` |
| Bei einem Absturz die Zeile im Code der App | `src/state.rs:120` |
| Die Version der App | `0.2.0` |
| Dein System, nur der Name | `windows` oder `linux` |
| Deine Grafikkarte und ihr Treiber | `GeForce RTX 4070 (32.0.15.6094)` |
| Die Uhrzeit und eine Zufallszahl für den Bericht | |

## Was nicht drinsteht

Dein Name, der Name deines Computers, deine Ordner, deine Spiele, deine Dateien oder was du in der App machst.

Ein Fehler kann einen Ordner oder ein Spiel nennen. Deshalb schneidet die App beides heraus, bevor der Bericht deinen PC verlässt. Darum steht im Beispiel `<path>`.

Jeder Dienst, mit dem du dich verbindest, sieht deine Internetadresse. Die App trägt im Bericht eine leere ein, und nur die wird gespeichert.

## Wann einer gesendet wird

Nur wenn die App selbst abstürzt oder wenn es ihr nicht gelingt, ANR zu installieren, zu aktualisieren oder zu entfernen, sich selbst zu aktualisieren, ein Fenster zu öffnen oder nach laufenden Spielen zu suchen. Derselbe Fehler wird pro Start der App nur einmal gesendet, und insgesamt sind es nie mehr als 20. Fehler aus der Zeit vor dem Einschalten werden nicht gesendet, Abstürze eines Spiels auch nicht.

## Wohin er geht

An [Sentry](https://sentry.io), einen Dienst, der Fehler sammelt, auf Servern in den USA und über eine verschlüsselte Verbindung. Dort liest sie der Entwickler dieser App, um die App zu verbessern. Sentry löscht jeden Bericht nach höchstens 90 Tagen.

## Sieh nach, was gesendet wurde

Die App schreibt jeden Bericht zuerst Wort für Wort in `error-reports.log` auf deinem PC und sendet ihn erst dann. Öffne die Datei in der App mit dem Knopf unter diesem Text oder hier:

- **Windows:** `%LOCALAPPDATA%\ANR Companion\error-reports.log`
- **Linux:** `~/.local/share/ANR Companion/error-reports.log`

Du kannst die Datei jederzeit löschen. Wenn du das nie getan hast und sie nicht da ist, wurde nichts gesendet.

## Ein- oder ausschalten

Nutze in den **Einstellungen** den Schalter **Fehlerberichte senden**. Sobald du ihn ausschaltest, wird nichts mehr gesendet.

**Fehler melden**, ebenfalls in den Einstellungen, ist etwas anderes: Damit öffnest du eine öffentliche Seite auf GitHub, auf der du den Bericht selbst schreibst.
