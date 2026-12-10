# lantern-media: Lantern Media

An independent media company with every person on their own machine: a YouTube
channel, a podcast on Buzzsprout, and a daily news site behind a CDN. It is where the
creator and publishing economy of the simulated internet is exercised end to end:
licensing music, delivering a cut to a video platform, Content ID, scheduling,
captions, a newsroom's desk and legal review, corrections and cache purges.

The world is a [blueprint](../../ops/engineering/blueprint.md): `world.yml` and the directories
beside it. `world.json` is generated and not edited by hand:

    cargo run -p cw-blueprint --bin cw-world -- build worlds/lantern-media/world.yml

It joins the built-in internet. 5 computers, 1 service of the company's own, overlays
on 2 internet services.

## People and their machines

| Person | Role | Machine | Works in |
|---|---|---|---|
| Kenji Mori (`kenji`) | Video editor; runs the delivery pipeline | `kenji-ws` (Ubuntu) | Kdenlive, terminal, browser |
| Priya Shah (`priya`) | Producer; owns the YouTube channel and the podcast | `priya-mac` (macOS) | browser |
| Tomas Reyes (`tomas`) | Reporter | `tomas-win` (Windows) | browser |
| Helen Park (`helen`) | Managing editor | `helen-mac` (macOS) | browser |
| Ruth Okoye (`ruth`) | Outside counsel, on her own connection | `ruth-pc` (Windows) | browser |

## Channels and services

| What | Where | At boot |
|---|---|---|
| YouTube channel *Lantern Media* (`@lanternmedia`) | `youtube` overlay | owner priya, team kenji, 184,000 subscribers, in the partner program, a bank account for payments, the upload key in `~kenji/pipeline.txt` |
| Podcast *Floor Notes* | `buzzsprout` overlay | owner priya, team kenji, no episodes yet; upload key in `~kenji/pipeline.txt` |
| Lantern Daily (`lanterndaily.example`) | `news` (press with a newsroom) | one story; staff tomas (reporter), helen (editor), ruth (legal); a one-hour CDN |
| Shutterstock | the internet's `shutterstock` | five tracks, four of them registered with YouTube's Content ID |

## Procedures

`procedures/` is written by
[`scripts/procedures/med_procedures.py`](../../scripts/procedures/med_procedures.py);
edit the script, not the JSON.

| Procedure | Who | What they do | GUI actions | Tool calls |
|---|---|---|---:|---:|
| `med-video-claim-dispute` | kenji (editor), priya (producer) | License a track, download it, render the cut in Kdenlive, deliver it with curl; set details and captions in Studio and schedule it; dispute the Content ID claim with the license certificate; wait out the claimant's 30-day review, after which the claim is released and the video has premiered | 102 | 27 |
| `med-newsroom-correction` | tomas (reporter), helen (editor), ruth (legal) | File a story, approve it into legal review, clear it, publish, read it on the site, correct a figure with a notice, purge the page from the CDN | 61 | 24 |
| `med-podcast-episode` | kenji (editor), priya (producer) | Deliver an episode to Buzzsprout with curl, title and publish it, submit the RSS feed to Spotify for Podcasters, and see the show picked up | 34 | 10 |
