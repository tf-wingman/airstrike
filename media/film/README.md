# AirStrike · Concept film

<p align="center">
  <a href="../../assets/airstrike-preview.webp">
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcset="../../assets/airstrike-poster.png">
      <img width="640" src="../../assets/airstrike-preview.webp" alt="A viewer gets permission denied. Reopening the file proves it changed. Follow the checks in the scene guide below.">
    </picture>
  </a><br>
  <strong>36 seconds</strong> · Silent loop · <a href="../../examples/README.md">Run the document demo</a> · <a href="../../README.md">Back to AirStrike</a>
</p>

**Download with sound** · MP4 · 1080p · 6.6 MiB<br>
https://raw.githubusercontent.com/tf-wingman/airstrike/main/assets/airstrike.mp4

## Scene guide

| Time | What happens |
| --- | --- |
| 00:04 | A person sets one rule for a document editor. Viewers cannot change files. An Agent writes two checks, one for the save response and one for the reopened file. |
| 00:09 | The Test Executor matches jobs to available Hosts dedicated to the project. |
| 00:14 | Code can compare file versions. An Agent can judge whether a summary accurately describes a document. |
| 00:19 | A matrix tracks each role and action. Green means passed, blue running, white untested, yellow blocked and red failed. |
| 00:25 | **Save** passes because the app reports “Permission denied.” **Reopen** fails because the viewer sees version 2 where version 1 should be. |

The film illustrates a test run. The [demo](../../examples/README.md) uses
sample responses to reproduce the failure on one Host.

<details>
<summary>Render and verify the film</summary>

Use Node.js 22 or newer, npm, FFmpeg and ffprobe. FFmpeg needs the
`libx264`, `aac` and `libwebp_anim` encoders. From the repository root, run

```sh
cd media/film
npm ci --ignore-scripts
npm run poster
npm run preview
npm run render
npm test
```

The first three scripts write the poster, silent WebP and full HD film to
[assets](../../assets/). The test decodes the MP4, checks the streams and
compares 24 frames with the storyboard.

The renderer animates the [interceptor](../../assets/airstrike-banner.svg)
and [insignia](../../assets/airstrike.svg) with local fonts from Fontsource.
[The score](score.mjs) synthesizes the music, flybys and instrument tones.
There is no narration.

</details>
