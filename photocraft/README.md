# Remove Backscatter for PhotoCraft

A filter plug-in for PhotoCraft (plug-in ABI v1). It takes the light of backscatter off the photo and keeps the grain and
the details below it. It changes pixels, so use it on a copy: LightCraft's **Edit in PhotoCraft** makes one.

1. Get `Backscatter.wasm`: [download it](../README.md#get-the-files), or build it with `photocraft/build.sh`.
   Building needs Rust from [rustup](https://rustup.rs) with `rustup target add wasm32-unknown-unknown`.
2. Add it to PhotoCraft: see [the setup steps](../README.md#set-up-the-photocraft-plug-in).
3. In LightCraft, choose **Photo > Edit In > Edit in PhotoCraft** (Shift-Command-E).
4. In PhotoCraft, choose **Filter > Plug-ins > Remove Backscatter…**, then save. LightCraft shows the result when you
   go back to it.

| Setting | |
|---|---|
| Strength | Higher also takes fainter specks. Default 50 |
| Largest speck | Diameter in pixels. Default 48 |
| Protect details | Higher keeps further away from sharp edges. Default 50 |

With a selection, only the selected part is cleaned. RGB and grayscale photos only.

Pale, blurred specks are taken up to about 2.5 times the largest speck's size, but only in open water. Wider ones stay.

Good to know: it finds bright islands by size and brightness, not by knowing what they are. Tiny shiny details, small
lettering and the spots of a fish can be dimmed. PhotoCraft stops a plug-in after 60 seconds; 12 megapixels took about 15
seconds on an Apple Silicon Mac, so a very large photo may need to be cleaned in parts, with selections.
