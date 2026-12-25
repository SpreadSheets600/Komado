You finish an episode, and your list on AniList knows it. You change the list on the website, and Komado knows it. That sounds simple until both change at once, or the internet is gone, or AniList says that is enough for now.

## Both ways with AniList

Komado compares three things: what is here, what is there, and what both agreed on the last time. Only with the third can it tell *you removed this here* from *it was added there*.

- A change here is sent after 15 seconds, so that ten quick changes become one message.
- Every half an hour it asks what changed there since the last time.
- Once a day it reads the whole list, in case something was missed.
- While incognito is on, nothing is sent.

The last 60 things it did are in a log you can read, under the settings of the list.

## Thirty questions a minute

AniList is free for everyone and therefore has a limit. Komado never tries to find out by hitting it. Every question goes through a single place that keeps count.

<details><summary>How the budget is kept</summary>

- 30 questions fit in a sliding window of 62 seconds, two more than a minute, to be safe.
- Work in the background has to leave 12 of them free, for what you open yourself.
- What counts is not the number of requests. AniList counts each list inside a question and each title that is saved. So Komado states what a question costs, and puts up to eight changes into one.
- Each answer says how much is left. If AniList lowers the limit, Komado follows.
- If it says 429, "too many", the door is shut for as long as it asks for, and a minute if it does not say.

Answers are kept: what is trending for 6 hours, other lists for 48.

</details>

## The other five

MyAnimeList, Kitsu, MangaUpdates, Shikimori and Bangumi are told how far you are. That goes one way only. Two-way sync between six lists that disagree would be a very good way to lose all of them.

If one of them cannot be reached, the change waits in the database and is sent later.

## Skip times

Another service, AniSkip, is asked when openings begin. It hears the number of the anime and the episode, and nothing about you beyond what every website sees: your internet address.

## What order a series goes in

AniList knows that one title is the sequel of another. Komado follows such links from title to title, up to 80 of them, and sorts what it finds. The answer is kept for a week.

## Tested on a copy

Sync can destroy a list that somebody kept for ten years. It is never tested on a real account. The tests have their own small AniList, [a script](REPO/blob/main/tests/site/anilist.py) that answers like the real one and also counts and refuses like it.
