# Sicherungen

In diesen Fällen hält Hradlo die Züge an, die Sie von der Bedienoberfläche steuern:

- Das Fenster und alle offenen Seiten antworten 6 s lang nicht. Die Abfahrtstafel zählt nicht als
  offene Seite.
- Die Verbindung zur Zentrale kommt nach einer Unterbrechung zurück.
- Sie beenden Hradlo.
- Hradlo selbst versagt. Es sendet dann vor seinem Ende allen Zügen einen Befehl zum Anhalten.

Diese Sicherungen gelten auch:

- Ist ein Abschnitt besetzt, bewegt sich seine Weiche erst nach Ihrer Bestätigung. Die Frage bleibt
  15 s über dem Gleisplan. Drücken Sie Esc oder klicken Sie in den Gleisplan, um sie abzubrechen.
  Hradlo zeigt dort auch abgelehnte Befehle.
- Stop kommt vor allen anderen wartenden Befehlen. Es beendet auch alle [Regeln](rules.md).
- Gekuppelte Loks halten gemeinsam an. Das gilt auch, wenn die Zentrale eine davon verliert oder ein
  anderer Fahrregler eine davon anhält.
- Im Automatikbetrieb hält ein Zug an, wenn ihn die Melder vor dem Ende seiner Fahrstraße verlieren.
  Hradlo nennt dann den Melder, den Sie prüfen sollen.
- Nach dem Start bewegt sich kein Zug von selbst. Bestätigen Sie zuerst die gespeicherten
  Positionen. Setzen Sie dann den Automatikbetrieb fort.
- Schweigt eine LocoNet-Zentrale 4 s lang, sendet Hradlo ihr eine Frage. Ohne Antwort gilt die
  Verbindung nach etwa 12 s als verloren. Hradlo verbindet sich dann neu.

![Die Frage, bevor eine Weiche in einem besetzten Abschnitt gestellt wird](../../images/de/question.webp)
