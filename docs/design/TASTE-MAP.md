# One's music as a map

A page that shows the artists somebody plays as places. Those the same people listen to stand near each other, and form areas.
It joins the history, the statistics and what there is to discover: one sees what one plays, how it changed, and what lies
next to it, and plays from any place.

Status: the server makes the map and tells it (`GET /api/discover/map`; `chorus-services/src/taste_map.rs`, the layout in
`chorus-domain/src/taste_map.rs`). The web (`/map`) and the phone show it under History.
Open [G-486]: a radio around a whole area.

## What it shows

- **A place** is an artist: larger the more they were played in the chosen time. The 300 most played have one.
- **An area** is a group of artists who belong together. It has a colour, and the name of the genre most of them share, else of
  its two most played artists.
- **What is new:** suggested artists stand among those they are suggested for, as empty circles, with the reason.
- **Time:** a slider goes through the years. The places stay where they are and only grow and shrink, so a change of taste is seen as
  such.
- **Playing:** a place starts a radio around the artist, an area one around its artists. The artist that plays now is lit.
- The same is there as a list, by area, for those who can't see a map or use it by keyboard.

## Where the places are

The map of music says who is near whom ([Discovery](DISCOVERY.md)). For the user's artists:

1. **Two artists are as near** as the map says, or as much as their lists of near artists have in common. Each keeps the 8
   strongest ties, weighed against its own strongest, so that nobody floats alone.
2. **They begin** where their ties already tell the areas apart, spread evenly.
3. **They move** 300 times: ties pull, all others push, and at the end nobody stands on another.
4. **Areas** are found by asking each artist again and again to which group most of its ties go. Pieces with more ties
   between them than chance would give then become one.

The same music gives the same map. A new map begins from the places of the one before, so nobody's world is turned around
overnight: it is made in the background once a day, and only when something was played since. The plays of each year and the
suggestions are read when it is opened. Without the map of music, what the sources said of the artists stands in for it.

**Tried** on one library with 1,875 artists played: the map of music knows those of 99 % of the plays. With 300 places, 79 % of
the five nearest of an artist are among the 15 that stand nearest to it; by chance it would be 5 %. It takes a few seconds, so it is never
made while somebody waits.
