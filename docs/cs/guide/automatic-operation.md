# Automatický provoz

Seznam „Lokomotivy“ je pod plánkem. U každé lokomotivy ukazuje její rychlost, stav a tlačítka:

- „Řídit“ otevře vedle seznamu ovladač lokomotivy. Můžete otevřít více ovladačů.
- „Poslat…“ pošle lokomotivu jednou na vybranou kolej.
- „Spustit řád“ spustí jízdní řád lokomotivy.

Tato tři tlačítka jsou v řádku vždy. Šedé tlačítko teď nemůžete použít. Další funkce jsou pod
tlačítkem „…“:

- „Jízdní řád“ upraví jízdní řád nebo založí nový.
- „Upravit lokomotivu“ otevře nastavení lokomotivy. Stejně funguje dvojklik na řádek.
- „Funkce“ tam jsou, když vlak jezdí automaticky.

![Seznam lokomotiv s tlačítky a ovladač](../../images/cs/locomotives.webp)

Lokomotiva může mít ikonu. Ukazuje ji seznam i ovladač. Ikonu vyberete v nastavení lokomotivy
tlačítkem „Ikona“. Na výběr je 26 druhů vozidel. Ikona ukazuje druh vozidla, ne přesný model. Její
dvě barvy můžete kdykoli změnit.

Vlak spustíte tak, že ho postavíte na výchozí kolej a kliknete na „Spustit řád“. Vlak si sám staví
cesty a svůj řád opakuje. Když kliknete na „Ukončit řád“, vlak ještě dojede domů. Plánek ukazuje
jména vlaků.

V úsecích s výhybkami drží vlak staniční rychlost. Při odjezdu ze stanice zrychlí 5 sekund po
příjezdu do posledního z těchto úseků. V úseku před další stanicí zpomalí. V úseku, který jste
označili jako pomalý, nezrychlí.

## Funkce

„Funkce“ v řádku jedoucího vlaku ukážou jeho světla, zvuky a další funkce. Používat je můžete
kdykoli za jízdy. Funkce můžete vybrat i v jízdním řádu. Hradlo je zapne jednou, při spuštění vlaku.

Lokomotiva má funkce F0 až F28. Hradlo vždy ukazuje F0 až F8, všechny funkce s popiskem a všechny
zapnuté funkce. Ostatní funkce ukáže tlačítko „F9–F28“. Popisky zadejte v nastavení lokomotivy.

LocoNet stav funkcí F9 až F28 nehlásí. Hradlo proto ukazuje poslední změnu od svého spuštění, ať ji
poslalo samo nebo jiný ovladač. Když má funkce nad F8 popisek nebo je v jízdním řádu, verze 0.2.6 a
starší plán neotevřou.

Lokomotiva může na okamžik ztratit napájení, například na špinavé koleji. Potom může jet dál bez
světel a zvuků. Na LocoNet proto Hradlo každých 5 sekund znovu posílá všechny zapnuté funkce. Seznam
povelů centrále to neukazuje.

## Úprava jízdního řádu

Jízdní řád vytvoříte klikáním na koleje, kde vlak zastavuje. Každá zastávka má dobu čekání. Každá
kolej má čas od vjezdu do zastavení. Když vlak zastavil moc brzy nebo pozdě, klikněte na „později“
nebo „dřív“. Každé kliknutí změní tento čas o půl sekundy. Když vlak nemůže jízdní řád projet,
Hradlo to hned ohlásí.

Pro posun v jízdním řádu přidejte zastávku za výhybkami a nastavte jí čekání 0. Vlak tam změní směr.
Když ho mění hned za výhybkou, musí být volný i úsek za touto zastávkou.

Plánek zvýrazní celou jízdu. Malý vlak ji projíždí rychleji než ve skutečnosti. Dokud je jízdní řád
otevřený, plánek neukazuje obsazené koleje a postavené cesty. Na jízdní řád nemají vliv.

![Úprava jízdního řádu, trasa vlaku je v plánku zvýrazněná](../../images/cs/timetable.webp)

## Poslání vlaku na kolej

Vlak můžete poslat na kolej jednou, bez jízdního řádu:

1. Klikněte v řádku lokomotivy na „Poslat…“.
2. Klikněte v plánku na cíl. Hradlo najde trasu a zvýrazní ji. Jízdu ukáže malý vlak.
3. Klikněte na „Jet“. Skutečný vlak si postaví cesty a v cíli zastaví.

![Trasa na vybranou kolej před odjezdem vlaku](../../images/cs/send.webp)

- Můžete kliknout na více kolejí. Vlak je projede v tomto pořadí. Poslední kolej je cíl. Když na ni
  kliknete znovu, zrušíte ji.
- Když má vlak cestou zastavit, zaškrtněte u koleje „zastaví tu“. Zadejte počet sekund. Potom vlak
  sám pokračuje.
- Když musí vlak změnit směr, Hradlo pro to přidá místo. Když chcete jiné místo, klikněte na něj a
  zaškrtněte „změní tu směr“.
- Na jinou kolej stejné stanice jede vlak posunem. Zajede za výhybky, změní směr a vrátí se. Když
  má kolejiště objet, zrušte zaškrtnutí „posunovat ve stanici, neobjíždět kolejiště“.
- Když nejkratší trasa vede přes vratnou smyčku, vlak smyčku použije. Stejným zhlavím pak může
  projet dvakrát. Za smyčkou je lokomotiva otočená opačně.
- Před první jízdou Hradlo neví, jak je lokomotiva otočená. Řekne vám to. Zkontrolujte, že je
  správně nastavené „lokomotivou vpřed“ nebo „lokomotivou vzad“. Hradlo si pak směr pamatuje, i po
  vratné smyčce a po ukončení. Když lokomotivou odjedete ručně, nastavení znovu zkontrolujte.
- Když je to možné, trasa se obsazeným kolejím vyhne. Když na trase něco stojí, vlak čeká na
  začátku, dokud nemůže projet celou.
- Když vlak zastavil moc brzy, klikněte na „Popojet“. Vlak se pak pohne o další půlsekundu. Hradlo
  si tento čas pamatuje pro příští jízdu stejné lokomotivy na tuto kolej.

![Posun: vlak zajede za výhybky a vrátí se na jinou kolej](../../images/cs/shunting.webp)

Vlak zůstane v cíli. Hradlo mu kolej drží, dokud neuděláte jednu z těchto věcí:

- Pošlete vlak na jinou kolej.
- Spustíte na výchozí koleji jeho jízdní řád.
- Kliknete na „Uvolnit úseky“, například když vlak z kolejiště sundáte.

Jízdu před odjezdem vlaku zrušíte tlačítkem „Zrušit jízdu“. Vlak na cestě zastavíte tlačítkem
„Převzít“. Potom ho řídíte ručně.

Snímač nepozná, jestli už konec vlaku opustil výhybku. Hradlo proto nikdy nenabídne trasu, na které
se musí výhybka přestavit v úseku, kterým vlak právě projel.

## Čekání a poruchy

Vlaky na sebe čekají tak, aby se nikdy nezablokovaly natrvalo. Po poruše vlak zastaví a jeho úseky
zůstanou zamčené. Příklady poruchy:

- Vlak nedojel.
- Výhybku přestavil jiný ovladač.

Vlak zkontrolujte. Potom klikněte na „Uvolnit úseky“.

## Odjezdy podle hodin

Hodiny kolejiště otevřete v záhlaví tlačítkem „Modelový čas“. Ukazují modelový čas a jeho rychlost,
od 1× do 100× skutečného času. Hodiny můžete také zastavit. Modelový čas stojí i tehdy, když je
pozastavený automatický provoz nebo vypnuté napájení kolejí. Vlaky kvůli tomu nemají zpoždění.

![Nastavení modelového času](../../images/cs/clock.webp)

Když u zastávky zaškrtnete „Odjezd podle hodin“, zastávka má čas odjezdu. Vlak na tento čas čeká.
Zpožděný vlak odjede, jakmile může, a Hradlo ukáže jeho zpoždění. Jízdní řád se pravidelně opakuje,
například každých 60 minut. Odjezd v 6:20 je pak také odjezd v 7:20 a 8:20. Na zastávce bez času
odjezdu vlak čeká zadaný počet sekund.

Odjezdová tabule ukazuje pět nejbližších odjezdů z jedné stanice. U každého je čas, vlak, cíl, kolej
a zpoždění. Otevřete ji přes „Více“ a „Odjezdová tabule“. Můžete ji otevřít i z okna hodin.

Tabule ukazuje vlaky, které mají aspoň jeden odjezd podle hodin. Ukazuje i jejich ostatní zastávky.
U zastávky bez času odjezdu Hradlo čas odhadne podle poslední jízdy. Odhadnutý čas má značku `~`.

Když chcete tabuli na jiném zařízení, zapněte „Povolit ovládání z dalších zařízení“. Potom otevřete
adresu s `/board` na konci. Tabule jen ukazuje odjezdy. Otevřený panel nenahrazuje, viz
[Pojistky](safeguards.md).

![Odjezdová tabule](../../images/cs/board.webp)

## Kde vlaky stály

Když jezdí automatické vlaky, Hradlo ukládá jejich polohy. Uloží i kolej, na kterou jste vlak
poslali. Po dalším spuštění vám tyto polohy ukáže spolu s údaji ze snímačů. Potom udělejte tyto
kroky:

1. Porovnejte seznam s kolejištěm.
2. Zaškrtnuté nechte jen vlaky, které tam opravdu stojí.
3. Potvrďte seznam.
4. Když byl některý vlak na cestě, klikněte na „Pokračovat“. Do té doby je automatický provoz
   pozastavený.

Vlaky pak pokračují ze svých poloh. Vlak, který jste nepotvrdili, dovezte na jeho výchozí kolej
ručně.

Hradlo si pamatuje i směr každé lokomotivy. Když je vlak na výchozí koleji otočený jinak, než jeho
řád potřebuje, Hradlo se před spuštěním zeptá.

Polohy jsou vedle plánu v souboru `layout.trains.json`. Simulátor má vlastní soubor
`layout.simulated-trains.json`. Svoje vlaky, výhybky a dekodéry má v souboru
`layout.simulator.json`. Simulované vlaky vrátíte na výchozí koleje tlačítkem „Vrátit vlaky domů“.

Hradlo si pamatuje i poslední polohy výhybek. Dokud centrála výhybku neohlásí, plánek ukazuje
poslední polohu. V popisku je pak „naposledy před vypnutím“. Kvůli této poloze neposílá Hradlo
centrále nic. Před každou jízdní cestou výhybku vždy znovu přestaví.
