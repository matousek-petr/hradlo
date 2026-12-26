# Automatic operation

The list "Locomotives" is below the plan. It shows each locomotive with its speed, its state and its
buttons:

- "Control" opens the throttle of the locomotive next to the list. You can open more than one
  throttle.
- "Send…" sends the locomotive to a track one time.
- "Start timetable" starts the timetable of the locomotive.

These three buttons are always in the row. If a button is gray, you cannot use it now. The button
"…" contains more functions:

- "Timetable" changes the timetable or makes a new one.
- "Edit the locomotive" opens the settings of the locomotive. A double-click on the row does the
  same.
- "Functions" is available while the train runs automatically.

![The list of locomotives with their buttons and a throttle](../images/en/locomotives.webp)

A locomotive can have an icon. The list and the throttle show this icon. To select it, open the
settings of the locomotive and click "Icon". There are 26 kinds of vehicles. An icon shows the kind
of vehicle, not the exact model. You can change its two colors at any time.

To start a train, put it on its home track and click "Start timetable". The train sets its own
routes and repeats its timetable. If you click "End timetable", the train completes its ride home.
The plan shows the names of the trains.

In sections with switches, a train keeps its station speed. When it leaves a station, it accelerates
5 seconds after it reaches the last of these sections. In the section before the next station, it
slows down. In a section that you marked as slow, it does not accelerate.

## Functions

"Functions" in the row of a running train shows its lights, sounds and other functions. You can use
them at any time during the ride. You can also select functions in the timetable. Hradlo turns these
on one time, when the train starts.

A locomotive has functions F0 to F28. Hradlo always shows F0 to F8, all functions with a name and
all functions that are on. To see the other functions, click "F9–F28". Enter the names in the
settings of the locomotive.

LocoNet does not report the state of F9 to F28. Thus Hradlo shows the last change since its start,
from Hradlo or from a different throttle. If a function above F8 has a name or is in a timetable,
version 0.2.6 and older cannot open the plan.

A locomotive can lose power for a moment, for example on a dirty track. It can then continue without
lights and sounds. Thus Hradlo sends all functions that are on to LocoNet again every 5 seconds. The
list of sent commands does not show this.

## Editing a timetable

To make a timetable, click the tracks where the train stops. Each stop has a waiting time. Each
track has a time from the entry to the stop. If a train stopped too early or too late, click "later"
or "sooner". Each click changes this time by half a second. If a train cannot do the timetable,
Hradlo tells you immediately.

For shunting in a timetable, add a stop behind the switches and set its waiting time to 0. The train
changes its direction there. If it changes its direction immediately behind a switch, the section
after this stop must be free.

The plan highlights the full ride. A small train shows the ride faster than in reality. While the
timetable is open, the plan does not show occupied tracks and set routes. They have no effect on the
timetable.

![A timetable being edited, the way of the train is highlighted on the plan](../images/en/timetable.webp)

## Sending a train to a track

You can send a train to a track one time, without a timetable:

1. Click "Send…" in the row of the locomotive.
2. Click the destination on the plan. Hradlo finds the way and highlights it. A small train shows
   the ride.
3. Click "Go". The real train sets its routes and stops at the destination.

![The way to the selected track before the train leaves](../images/en/send.webp)

- You can click more than one track. The train goes to the tracks in this sequence. The last track
  is the destination. To remove the last track, click it again.
- To stop the train on the way, tick "it stops here" for a track. Enter the number of seconds. After
  this time, the train continues automatically.
- If the train must change its direction, Hradlo adds a place for this. To use a different place,
  click it and tick "it changes direction here".
- For a different track of the same station, the train uses shunting. It goes behind the switches,
  changes its direction and comes back. To send the train around the layout, remove the tick from
  "shunt in the station, do not go around".
- If the shortest way goes around a return loop, the train uses the loop. It can then pass the same
  station throat two times. After the loop, the locomotive points in the opposite direction.
- Before its first ride, Hradlo does not know the direction of a locomotive. It tells you this. Make
  sure that the setting "locomotive forward" or "locomotive backward" is correct. Hradlo then
  remembers the direction, also after a return loop and after you close it. If you drive the
  locomotive away by hand, check the setting again.
- If possible, the way does not use occupied tracks. If something stands on the way, the train waits
  at the start until it can go all the way.
- If the train stopped too early, click "Move up". The train then moves for half a second more.
  Hradlo remembers this time for the next ride of this locomotive to this track.

![Shunting: the train goes behind the switches and comes back to a different track](../images/en/shunting.webp)

The train stays at its destination. Hradlo keeps the track for this train until you do one of these:

- You send the train to a different track.
- You start its timetable on its home track.
- You click "Release sections", for example after you remove the train from the layout.

To cancel the ride before the train leaves, click "Cancel the ride". To stop the train on its way,
click "Take over". You then control the train by hand.

A sensor cannot tell if the end of a train is clear of a switch. Thus Hradlo never offers a way on
which a switch must move in the section that the train just passed.

## Waiting and faults

Trains wait for each other, so that they never block each other permanently. After a fault, the
train stops and its sections stay locked. These are examples of a fault:

- The train did not arrive.
- A different throttle moved a switch.

Examine the train. Then click "Release sections".

## Departures by the clock

To open the clock of the layout, click "Model time" in the header. The clock shows the model time
and its speed, from 1× to 100× the real time. You can also stop the clock. The model time stops
while automatic operation is paused or while the track power is off. Thus this does not delay the
trains.

![Settings of the model time](../images/en/clock.webp)

If you tick "Departure by the clock" for a stop, the stop has a departure time. The train waits for
this time. A late train leaves as soon as possible, and Hradlo shows its delay. The timetable
repeats regularly, for example every 60 minutes. A departure at 6:20 is then also a departure at
7:20 and 8:20. At a stop without a departure time, the train waits for its number of seconds.

The departure board shows the next five departures from one station. It shows the time, the train,
the destination, the track and the delay. To open it, click "More" and then "Departure board". You
can also open it from the window of the clock.

The board shows the trains that have a minimum of one departure by the clock. It also shows their
other stops. For a stop without a departure time, Hradlo estimates the time from the last ride. An
estimated time has the mark `~`.

To open the board on a different device, turn on "Allow control from other devices". Then open the
address with `/board` at its end. The board only shows the departures. It does not replace an open
panel, see [Safeguards](safeguards.md).

![The departure board](../images/en/board.webp)

## Where the trains stood

While automatic trains run, Hradlo saves their positions. It also saves the track to which you sent a
train. After the next start, it shows you these positions together with the data from the sensors.
Then do these steps:

1. Compare the list with the layout.
2. Keep the tick only for trains that are really there.
3. Confirm the list.
4. If a train was on its way, click "Continue". Until then, automatic operation is paused.

The trains then continue from their positions. If you did not confirm a train, drive it to its home
track by hand.

Hradlo also remembers the direction of each locomotive. If a train on its home track points in the
wrong direction for its timetable, Hradlo asks you before the start.

The positions are next to the plan in `layout.trains.json`. The simulator has its own file,
`layout.simulated-trains.json`. It keeps its trains, switches and decoders in
`layout.simulator.json`. To put the simulated trains back on their home tracks, click "Return trains
home".

Hradlo also remembers the last positions of switches. The plan shows the last position until the
command station reports the switch. The tooltip then contains "the last known before closing".
Hradlo sends nothing to the command station because of this position. Before each train route, it
always sets the switch again.
