# More than one local player in a match

[Playing together](../../../book/together.md#give-each-player-a-view) gives two to four local players a
shared picture or a pane each. The next question is how a second local person joins an online match.

## What is true now

Each run has one session. Each local player sees the same committed tick through a separate viewer.
[Presentation](../../../crates/thrum-game/src/presentation.rs) keeps the pair of publications and the viewers.
[The frame driver](../../../crates/thrum-game/src/presentation/driver.rs) visits them in seat order.
A menu can take one player's controls while a neighbour plays on. The first player can request a save.
A rewind must clear pending requests, shake and kick for every viewer. A correction that only replaces
the event baseline keeps the effects already being shown.

A [monitor](../../../book/scenes3d.md#show-another-camera-on-a-monitor) is a camera, without a seat or a
second copy of the game. [Comparing two versions](../../../book/compare.md#play-two-versions-side-by-side)
takes two runs. Keep input, histories and responses separate even when both runs use the same device.

## One link, several seats

Today a match connection asks for one seat. Give a connected player a way to ask for a second one later.
The host can grant a slot and a token for that player, or explain that the room is full, closed or finished.
The first player stays connected throughout. Each batch of inputs must say which slot made it.

Try a late join, a refusal, a second player leaving, and a link lost with both players still there.
Retain one token per seat. On reconnect let the first player return even if the second seat has gone.
Check each peer's roster, the controls each character receives and the final replay digest. A matching
digest alone can hide a lost request when every peer missed the same press.

## What to measure

- Compare one whole view with two halves and four quarters, near together and far apart, on Metal and in
  Chrome. Include trees, a lake and a room at night. Keep the sum of the pane areas fixed.
- Check time spent preparing the world separately from time per eye. Include temporal history resets,
  shadow updates and memory held across frames. Move one player indoors while the other looks at the sky.
- On a streamed map, choose which places stay loaded from every player who can reach them.

## Earlier cost measurements

This experiment estimated the cost of sharing work by omitting passes. Repeat it with the current renderer
before picking a default. It used an M3 Max on 24 December 2026, a release build, off-screen, the standard
look with rays, no governor and the three places of
`examples/lamplight`. GPU ms at the 20th percentile of 90 to 300 pictures, the kinds drawn in turn, at a load of 18 to
74 with other programs on the GPU. "Shared" is a second half that leaves out the passes it would share.

| 1920 × 1080 | One whole view | Two halves that share nothing | 30 m apart | 8 m | 2 m |
| --- | --- | --- | --- | --- | --- |
| Yard, noon | 10.7 | 15.2 | 14.5 | 14.4 | 13.4 |
| Street, dusk, lamps | 16.8 | 21.0 | 19.3 | 19.1 | 18.1 |
| Room, night | 16.7 | 21.0 | 20.3 | 20.0 | 19.2 |

- **Sharing gives back 1 to 3 ms of 15 to 21, and mostly memory.** Probes were estimated to add 0.4 to 0.8 at 8 and 30 m.
  The Sun's maps cost 0.6.
- **Four quarters cost 1.6 to 2.3 whole views.** Any view takes the processor 2.2 to 3.6 ms. One whole view holds 1.23
  GB and a half 0.97 more, and 671 MB of each was Sun maps, which now hold 212. In 2D a half took 0.16 ms, with 5,000 moving circles.

Two people 8 m apart, drawn at two thirds of the screen's size. In brackets without bounced light and reflections:

| | One, 1920 × 1080 | Two, 1920 × 1080 | Two, 2560 × 1440 | One, the Mac's panel | Two, the Mac's panel |
| --- | --- | --- | --- | --- | --- |
| Yard | 8.4 | 11.8 (8.7) | 14.1 (10.8) | 18.6 | 22.9 (17.4) |
| Street | 12.4 | 15.6 (11.0) | 20.0 (13.7) | 28.2 | 30.1 (19.8) |
| Room | 11.8 | 15.0 (11.3) | 20.3 (14.6) | 30.3 | 33.7 (23.4) |
