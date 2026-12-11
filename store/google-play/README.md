# Google Play listing artwork

| Play Console field | English (United States) upload | Source |
| --- | --- | --- |
| App icon | [icon.png](en-US/images/icon.png) · 512 × 512 RGBA | [Day-Plan app icon](../../resource/icons/icon.svg) |
| Feature graphic | [featureGraphic.png](en-US/images/featureGraphic.png) · 1024 × 500 RGB | [Feature graphic](feature-graphic.svg) |

Day CLI 0.7.21 stages the listing text and selected screenshots. Its generated Play release lane sets `skip_upload_images: true`. To publish this artwork, upload both PNGs under **Main store listing → Graphics** in Play Console and send the listing changes for review. With managed publishing enabled, choose **Publish changes** after approval. [Google Play preview assets](https://support.google.com/googleplay/android-developer/answer/9866151?hl=en) · [Publishing controls](https://support.google.com/googleplay/android-developer/answer/9859654?hl=en)

To regenerate the PNGs from the repository root, use librsvg, ImageMagick, and the Inter Bold typeface for the banner.

```sh
art=store/google-play
notice='Copyright 2026 The App Fair Project. SPDX-License-Identifier: CC-BY-SA-4.0'
rsvg-convert --width 512 --height 512 resource/icons/icon.svg |
  magick png:- -set comment "$notice" -define png:exclude-chunks=date,time "PNG32:$art/en-US/images/icon.png"
rsvg-convert "$art/feature-graphic.svg" |
  magick png:- -set comment "$notice" -define png:exclude-chunks=date,time "PNG24:$art/en-US/images/featureGraphic.png"
```

Artwork © 2026 The App Fair Project. [CC-BY-SA-4.0](https://creativecommons.org/licenses/by-sa/4.0/)
