# Gallery+

[Türkçe](README.tr.md)

A fast photo explorer for Windows. Go through your folders, put a heart on the photos you like, keep the folders you use
most at the top, and see the film simulation recipe of every Fujifilm photo.

**[Download Gallery+ for Windows](../../releases/latest/download/GalleryPlusSetup.exe)** and see [how to install it](#install).

![A folder sorted by day, with hearts on the favorites and on the small pictures of the folders, and the recipe of the chosen photo](docs/folder.png)

## What it does

- Shows photos, RAW files and videos by day, with their size, format and film simulation
- **Favorites:** a heart on every photo you like, also on the small pictures of folders, and all of them together on one page
- **Pinned folders** at the top of the side bar
- **Videos** play right in the app, with a volume control that remembers how loud you like it
- **Turns** photos and videos by 90 degrees to the left or right, without changing the files
- Moves, copies, renames and deletes, with a JPEG and its RAW file always together. Deleted files go to the Recycle Bin, and Ctrl+Z takes a move back
- Finds photos by name or film simulation, and shows the full recipe: dynamic range, grain, white balance, tone curve and more
- Starts in a fraction of a second. The app is a single file of under 2 MB, written in Rust

## Install

You need a PC with Windows 11. Windows 10 (version 2004 or later) should work too, but hasn't been tried.

1. **[Download the setup](../../releases/latest/download/GalleryPlusSetup.exe)**. It is one file named GalleryPlusSetup, about 3 MB.
2. Open it from your browser's list of downloads, or from your **Downloads** folder.
3. Choose **Install**. If you don't want a shortcut on your desktop, untick the box first.
   The recommended folder suits most people. To install somewhere else, on another drive for example, choose **Change** first.
4. Choose **Open Gallery+**.

<img src="docs/setup.png" width="49%" alt="The first page of the setup, with the folder to install to, a box for a desktop shortcut and a button to install"> <img src="docs/setup-done.png" width="49%" alt="The last page, with a button to open the app">

That's all. There is nothing else to download or set up.

### If your PC warns you

Gallery+ is new and doesn't have a paid signature, so your browser or Windows may say that they don't know it. Go on only if
you downloaded it from this page.

| What you see | What to do |
| --- | --- |
| Edge says the file "isn't commonly downloaded" | Point at the file in the list of downloads and choose **…**, then **Keep**, **Show more** and **Keep anyway** |
| A blue window says "Windows protected your PC" | Choose **More info**, then **Run anyway** |
| The setup says "Windows doesn't allow installing in that folder" | Some folders, such as Program Files, belong to Windows. Choose another one, or **Reset** for the recommended one |
| Windows says that Smart App Control blocked the app | Windows makes no exceptions here, so the app can't be installed on this PC for now |

### Later

- **To update,** [download the setup](../../releases/latest/download/GalleryPlusSetup.exe) again and open it. It finds the app wherever you installed it.
- **Your favorites stay.** They are kept apart from the app, and no update touches them.
- **To move the app to another folder,** open the setup, choose **Change**, pick the folder and choose **Move**.
- **To remove the app,** open Windows' **Settings > Apps > Installed apps** and find Gallery+. Your photos and videos stay, and so do your
  favorites, unless you tick the box that deletes them.

## Favorites

![All favorites on one page](docs/favorites.png)

Click the heart on a photo, or press F. **Favorites** in the side bar shows them all, wherever they are, and every folder says how many are inside.

- A JPEG and its RAW file are one favorite.
- Hearts go along when you rename or move photos or folders in the app. If another program moved a photo, it gets its heart back
  when you open the folder it is in now.
- They are kept in `%LOCALAPPDATA%\GalleryPlus\favorites.json`. The app also keeps the state before the last change, and one for each of the last ten days
  you changed something, in the `backup` folder beside it. If the file is ever damaged or gone, the app goes on with the last good one by itself.

## Look closer

![A photo in the large view, with buttons to turn it](docs/large.png)

- **Look:** double-click a photo to open it large. Roll the mouse wheel to zoom in and out where the mouse points,
  or double-click the photo to zoom in on that spot. Drag to look around, or to slide to the next one when you aren't zoomed in.
- **Turn:** use the round arrows, or press R for right and Shift+R for left. The app remembers it. Other programs still show the photo as it was,
  because the file itself isn't changed.
- **Sound:** the slider beside the video sets how loud it is, and a click on the speaker switches the sound off and on.

![A video with its sound control](docs/video.png)

### Keys and mouse

| Key | Action |
| --- | --- |
| Arrow keys | Move between photos |
| Enter, or double click | Open or close the large view |
| F | Add or remove a heart |
| R, Shift+R | Turn right or left |
| Space | Select or unselect, or play a video in the large view |
| Up, Down, M | Louder, quieter, or no sound while a video is open |
| Ctrl+A, Ctrl+click, Shift+click | Select everything shown, one more, or a range |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut and paste files, also to and from File Explorer |
| F2, Delete, Ctrl+Z | Rename, delete, take back |
| Ctrl+F | Search by name or film simulation |
| Ctrl+Shift+N | New folder |
| Alt+Left, Alt+Right, Alt+Up | Back, forward, one folder up |
| Right click | Everything that can be done with a photo or folder. This is also how folders are pinned |
| Drag | Move photos to a folder, or hold Ctrl to copy them. They can also be dragged to other programs |

## If something doesn't work

| What you see | What to do |
| --- | --- |
| "Windows can't play this video here" | Install *HEVC Video Extensions* from the Microsoft Store. Windows needs it for videos from newer cameras |
| A HEIF or RAW photo has no picture | Install *HEIF Image Extensions* or *Raw Image Extension* from the Microsoft Store |
| A favorite is missing | It may be on a drive that isn't connected. It comes back with the drive |

The app writes problems down in `%LOCALAPPDATA%\GalleryPlus\log.txt`. If you attach it to an issue, read through it first.

## Privacy

No account, no ads, no tracking. The app never uses the internet, and everything it remembers stays in that one folder on your PC.

## Build it yourself

You need a current [Rust](https://rustup.rs) with the C++ build tools it asks for.

```powershell
cargo run --release -p gallery-plus
```

opens the app, and this makes the setup, `dist\GalleryPlusSetup.exe`:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

`cargo test` runs the checks. They draw the app and the setup into memory, so no window opens, and work with made-up photos in a folder of their own.

| Folder | What is in it |
| --- | --- |
| `app` | The app |
| `setup` | Installing, updating and removing |
| `kit` | What both share: drawing with the graphics card, the look, and small helpers for Windows |

There is no framework underneath. The app draws its window with Direct2D, lets Windows decode the pictures and play the videos, and uses one package,
[windows](https://github.com/microsoft/windows-rs), to reach them.

## Credits

The look comes from [Fuji Desktop](https://github.com/BugKillR/fuji-desktop), an app that imports photos from Fujifilm cameras. The typeface is [Geist](https://github.com/vercel/geist-font)
and the icons are from [Lucide](https://lucide.dev). Their licenses are in [THIRD-PARTY.txt](THIRD-PARTY.txt). The landscapes in the pictures above are drawn by the checks.

## License

[MIT](LICENSE). FUJIFILM and the names of its cameras and film simulations are trademarks of FUJIFILM Corporation, and are
used here only to say what the app shows. Gallery+ is not made, approved or supported by Fujifilm.
