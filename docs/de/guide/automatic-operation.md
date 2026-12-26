# Automatikbetrieb

Die Liste „Loks“ steht unter dem Gleisplan. Sie zeigt jede Lok mit ihrer Geschwindigkeit, ihrem
Zustand und ihren Schaltflächen:

- „Steuern“ öffnet den Fahrregler der Lok neben der Liste. Sie können mehrere Fahrregler öffnen.
- „Senden…“ schickt die Lok einmal auf ein Gleis.
- „Fahrplan starten“ startet den Fahrplan der Lok.

Diese drei Schaltflächen stehen immer in der Zeile. Eine graue Schaltfläche können Sie gerade nicht
verwenden. Die Schaltfläche „…“ enthält weitere Funktionen:

- „Fahrplan“ ändert den Fahrplan oder legt einen neuen an.
- „Lok bearbeiten“ öffnet die Einstellungen der Lok. Ein Doppelklick auf die Zeile tut dasselbe.
- „Funktionen“ gibt es, während der Zug automatisch fährt.

![Die Liste der Loks mit ihren Schaltflächen und ein Fahrregler](../../images/de/locomotives.webp)

Eine Lok kann ein Icon haben. Die Liste und der Fahrregler zeigen dieses Icon. Klicken Sie in den
Einstellungen der Lok auf „Icon“. Es gibt 26 Arten von Fahrzeugen. Ein Icon zeigt die Art des
Fahrzeugs, nicht das genaue Modell. Sie können seine zwei Farben jederzeit ändern.

Stellen Sie einen Zug auf sein Heimatgleis und klicken Sie auf „Fahrplan starten“, um ihn zu
starten. Der Zug stellt seine Fahrstraßen selbst ein und wiederholt seinen Fahrplan. Klicken Sie auf
„Fahrplan beenden“, fährt der Zug noch nach Hause. Der Gleisplan zeigt die Namen der Züge.

In Abschnitten mit Weichen hält ein Zug seine Bahnhofsgeschwindigkeit. Bei der Ausfahrt beschleunigt
er 5 Sekunden nach dem Erreichen des letzten dieser Abschnitte. Im Abschnitt vor dem nächsten
Bahnhof bremst er ab. In einem Abschnitt, den Sie als langsam markiert haben, beschleunigt er nicht.

## Funktionen

„Funktionen“ in der Zeile eines fahrenden Zuges zeigt sein Licht, seine Geräusche und andere
Funktionen. Sie können sie während der Fahrt jederzeit verwenden. Sie können Funktionen auch im
Fahrplan wählen. Hradlo schaltet sie einmal ein, beim Start des Zuges.

Eine Lok hat die Funktionen F0 bis F28. Hradlo zeigt immer F0 bis F8, alle Funktionen mit einem
Namen und alle eingeschalteten Funktionen. Klicken Sie auf „F9–F28“, um die anderen Funktionen zu
sehen. Geben Sie die Namen in den Einstellungen der Lok ein.

LocoNet meldet den Zustand von F9 bis F28 nicht. Hradlo zeigt daher die letzte Änderung seit seinem
Start, von Hradlo oder von einem anderen Fahrregler. Hat eine Funktion über F8 einen Namen oder
steht sie in einem Fahrplan, können Version 0.2.6 und ältere den Gleisplan nicht öffnen.

Eine Lok kann kurz den Strom verlieren, zum Beispiel auf einem schmutzigen Gleis. Sie fährt dann
manchmal ohne Licht und Geräusche weiter. Hradlo sendet daher alle eingeschalteten Funktionen alle 5
Sekunden erneut an LocoNet. Die Liste der gesendeten Befehle zeigt das nicht.

## Einen Fahrplan bearbeiten

Klicken Sie für einen Fahrplan auf die Gleise, auf denen der Zug hält. Jeder Halt hat eine
Wartezeit. Jedes Gleis hat eine Zeit von der Einfahrt bis zum Stillstand. Hat ein Zug zu früh oder
zu spät gehalten, klicken Sie auf „später“ oder „früher“. Jeder Klick ändert diese Zeit um eine
halbe Sekunde. Kann ein Zug den Fahrplan nicht fahren, meldet Hradlo das sofort.

Fügen Sie zum Rangieren im Fahrplan einen Halt hinter den Weichen ein und stellen Sie seine Wartezeit
auf 0. Der Zug wechselt dort die Richtung. Wechselt er sie direkt hinter einer Weiche, muss auch der
Abschnitt nach diesem Halt frei sein.

Der Gleisplan hebt die ganze Fahrt hervor. Ein kleiner Zug zeigt die Fahrt schneller als in
Wirklichkeit. Solange der Fahrplan offen ist, zeigt der Gleisplan keine besetzten Gleise und keine
eingestellten Fahrstraßen. Sie haben keinen Einfluss auf den Fahrplan.

![Ein Fahrplan wird bearbeitet, der Weg des Zuges ist im Gleisplan hervorgehoben](../../images/de/timetable.webp)

## Einen Zug auf ein Gleis senden

Sie können einen Zug einmal auf ein Gleis schicken, ohne Fahrplan:

1. Klicken Sie in der Zeile der Lok auf „Senden…“.
2. Klicken Sie im Gleisplan auf das Ziel. Hradlo sucht den Weg und hebt ihn hervor. Ein kleiner Zug
   zeigt die Fahrt.
3. Klicken Sie auf „Losfahren“. Der echte Zug stellt seine Fahrstraßen ein und hält am Ziel.

![Der Weg zum gewählten Gleis vor der Abfahrt des Zuges](../../images/de/send.webp)

- Sie können auf mehrere Gleise klicken. Der Zug fährt in dieser Reihenfolge darüber. Das letzte
  Gleis ist das Ziel. Klicken Sie noch einmal darauf, um es zu entfernen.
- Soll der Zug unterwegs halten, haken Sie bei einem Gleis „hält hier an“ an. Geben Sie die Zahl der
  Sekunden ein. Danach fährt der Zug von selbst weiter.
- Muss der Zug die Richtung wechseln, fügt Hradlo dafür eine Stelle hinzu. Wollen Sie eine andere
  Stelle, klicken Sie darauf und haken Sie „wechselt hier die Fahrtrichtung“ an.
- Auf ein anderes Gleis desselben Bahnhofs fährt der Zug durch Rangieren. Er fährt hinter die
  Weichen, wechselt die Richtung und kommt zurück. Soll er um die Anlage fahren, entfernen Sie den
  Haken bei „im Bahnhof rangieren, nicht außen herum fahren“.
- Führt der kürzeste Weg über eine Kehrschleife, nimmt der Zug die Schleife. Er kann dann zweimal
  über dasselbe Bahnhofsvorfeld fahren. Nach der Schleife steht die Lok andersherum.
- Vor der ersten Fahrt weiß Hradlo nicht, wie herum eine Lok steht. Es sagt Ihnen das. Prüfen Sie,
  ob die Einstellung „Lok vorwärts“ oder „Lok rückwärts“ stimmt. Hradlo merkt sich dann die
  Richtung, auch nach einer Kehrschleife und nach dem Beenden. Fahren Sie die Lok von Hand weg,
  prüfen Sie die Einstellung erneut.
- Wenn möglich, meidet der Weg besetzte Gleise. Steht etwas auf dem Weg, wartet der Zug am Anfang,
  bis er den ganzen Weg fahren kann.
- Hat der Zug zu früh gehalten, klicken Sie auf „Vorrücken“. Der Zug bewegt sich dann eine weitere
  halbe Sekunde. Hradlo merkt sich diese Zeit für die nächste Fahrt dieser Lok auf dieses Gleis.

![Rangieren: Der Zug fährt hinter die Weichen und kommt auf ein anderes Gleis zurück](../../images/de/shunting.webp)

Der Zug bleibt am Ziel. Hradlo hält das Gleis für ihn frei, bis Sie eines davon tun:

- Sie schicken den Zug auf ein anderes Gleis.
- Sie starten auf seinem Heimatgleis seinen Fahrplan.
- Sie klicken auf „Abschnitte freigeben“, zum Beispiel nachdem Sie den Zug von der Anlage genommen
  haben.

Klicken Sie vor der Abfahrt auf „Fahrt abbrechen“, um die Fahrt abzubrechen. Klicken Sie unterwegs
auf „Übernehmen“, um den Zug anzuhalten. Sie steuern ihn dann von Hand.

Ein Melder erkennt nicht, ob das Ende eines Zuges eine Weiche verlassen hat. Hradlo bietet daher nie
einen Weg an, auf dem sich eine Weiche im gerade befahrenen Abschnitt bewegen muss.

## Warten und Störungen

Züge warten so aufeinander, dass sie sich nie dauerhaft blockieren. Nach einer Störung hält der Zug
an, und seine Abschnitte bleiben verschlossen. Beispiele für eine Störung:

- Der Zug ist nicht angekommen.
- Ein anderer Fahrregler hat eine Weiche gestellt.

Prüfen Sie den Zug. Klicken Sie dann auf „Abschnitte freigeben“.

## Abfahrten nach der Uhr

Klicken Sie in der Kopfzeile auf „Modellzeit“, um die Uhr der Anlage zu öffnen. Die Uhr zeigt die
Modellzeit und ihre Geschwindigkeit, von 1× bis 100× der echten Zeit. Sie können die Uhr auch
anhalten. Die Modellzeit steht, solange der Automatikbetrieb angehalten oder die Gleisspannung aus
ist. Die Züge bekommen dadurch keine Verspätung.

![Einstellungen der Modellzeit](../../images/de/clock.webp)

Haken Sie bei einem Halt „Abfahrt nach der Uhr“ an, hat der Halt eine Abfahrtszeit. Der Zug wartet
auf diese Zeit. Ein verspäteter Zug fährt so bald wie möglich ab, und Hradlo zeigt seine Verspätung.
Der Fahrplan wiederholt sich regelmäßig, zum Beispiel alle 60 Minuten. Eine Abfahrt um 6:20 ist dann
auch eine Abfahrt um 7:20 und 8:20. An einem Halt ohne Abfahrtszeit wartet der Zug die eingegebene
Zahl von Sekunden.

Die Abfahrtstafel zeigt die nächsten fünf Abfahrten eines Bahnhofs. Sie zeigt Zeit, Zug, Ziel, Gleis
und Verspätung. Klicken Sie auf „Mehr“ und dann auf „Abfahrtstafel“. Sie können die Tafel auch aus
dem Fenster der Uhr öffnen.

Die Tafel zeigt die Züge mit mindestens einer Abfahrt nach der Uhr. Sie zeigt auch deren andere
Halte. Bei einem Halt ohne Abfahrtszeit schätzt Hradlo die Zeit nach der letzten Fahrt. Eine
geschätzte Zeit hat das Zeichen `~`.

Schalten Sie „Steuerung von weiteren Geräten erlauben“ ein, um die Tafel auf einem anderen Gerät zu
öffnen. Öffnen Sie dann die Adresse mit `/board` am Ende. Die Tafel zeigt nur die Abfahrten. Sie
ersetzt keine offene Bedienoberfläche, siehe [Sicherungen](safeguards.md).

![Die Abfahrtstafel](../../images/de/board.webp)

## Wo die Züge standen

Während automatische Züge fahren, speichert Hradlo ihre Positionen. Es speichert auch das Gleis, auf
das Sie einen Zug gesendet haben. Nach dem nächsten Start zeigt es Ihnen diese Positionen zusammen mit
den Daten der Melder. Führen Sie dann diese Schritte aus:

1. Vergleichen Sie die Liste mit der Anlage.
2. Lassen Sie nur die Züge angehakt, die wirklich dort stehen.
3. Bestätigen Sie die Liste.
4. War ein Zug unterwegs, klicken Sie auf „Weiter“. Bis dahin ist der Automatikbetrieb angehalten.

Die Züge fahren dann von ihren Positionen weiter. Bringen Sie einen Zug, den Sie nicht bestätigt
haben, von Hand auf sein Heimatgleis.

Hradlo merkt sich auch die Richtung jeder Lok. Steht ein Zug auf seinem Heimatgleis falsch herum für
seinen Fahrplan, fragt Hradlo Sie vor dem Start.

Die Positionen liegen neben dem Gleisplan in `layout.trains.json`. Der Simulator hat seine eigene
Datei `layout.simulated-trains.json`. Seine Züge, Weichen und Decoder speichert er in
`layout.simulator.json`. Klicken Sie auf „Züge nach Hause stellen“, um die simulierten Züge auf ihre
Heimatgleise zurückzusetzen.

Hradlo merkt sich auch die letzten Stellungen der Weichen. Der Gleisplan zeigt die letzte Stellung,
bis die Zentrale die Weiche meldet. Der Hinweistext enthält dann „zuletzt vor dem Beenden“. Wegen
dieser Stellung sendet Hradlo der Zentrale nichts. Vor jeder Fahrstraße stellt es die Weiche immer
neu.
