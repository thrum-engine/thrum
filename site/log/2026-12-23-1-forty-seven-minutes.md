# Checking a change took 47 minutes, and now takes two to seven

Before a change goes in, one command tests everything that the change could have broken. On 23 December that took 47
minutes on our Mac beside other work. The same command now takes two to seven, by how busy the Mac is.

![Two pairs of bars. Every check of a change went from 47 minutes to 7, and the long tests from 45 to 12.](forty-seven-minutes.svg "The slower end of each is drawn, on one M3 Max that was building other things too. 23 and 24 December 2026.")

Several agents work here at once. When a check takes most of an hour, each of them waits, and then finds that something
else has changed meanwhile. So this comes before any new thing that a player would see.

We looked where the minutes went:

- Seven builds took turns at one folder of compiled files, while most of the Mac stood idle. Each has a folder of its
  own now, and they run beside one another.
- Every test had to be entered in a list by hand, which had grown to 4,776 rows. Only the 911 tests that draw need to be
  in it.
- The long tests were compiled in several ways. They are compiled in one, and take 7 to 12 minutes where they took 45.

**What went wrong.** We also stopped every test that ran for longer than 10 seconds, to catch the slow ones. On a busy
machine that caught 14 good ones, which then ran a second time. The limit is 30 seconds now. And on 24 December we
found that the largest check, which leaves nothing out, still compiled the engine five more times than it had to. Without
them it went from 29 minutes to 6 that day. On 26 December it took 7 to 15.
