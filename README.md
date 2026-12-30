# Gallery+

[Türkçe](README.tr.md)

A fast photo explorer for Windows. Go through your folders, put a heart on the photos you like, keep the folders you use
most at the top, and see the film simulation recipe of every Fujifilm photo.

**[Download Gallery+ for Windows](../../releases/latest/download/GalleryPlusSetup.exe)** and see [how to install it](#install).

![A folder sorted by day, with hearts on the favorites and on the small pictures of the folders, and the recipe of the chosen photo](docs/folder.png)

## What it does

- Shows photos, RAW files and videos by day, with their size, format and film simulation
- **Favorites:** a heart on every photo you like, also on the small pictures of folders, and all of them together on one page
- **Albums** gather photos from any folder under a name, for example the ones you want to share. The files stay where they are, and nothing is copied
- **People:** finds the people in your photos by their faces and puts the photos of each of them together, like a phone does. It works without the internet, and nothing leaves your PC
- **Hidden folders** stay out of your photos, for example the pictures that belong to games
- **Secure folders** are only shown in the app after you enter your PIN
- **Pinned folders** at the top of the side bar. Click **Pinned** to close or open the list
- **Drag the lines** beside the side bar and the details to make them wider or narrower. A double click brings back the usual width
- **Folders** stand above the photos, or among them on the day they were created. **Folders on top** switches between the two, and the app remembers it. A folder without a photo or video anywhere in it isn't shown there, only in the side bar
- **Full screen** with nothing but the photo, and a **slideshow** that goes through the folder by itself. GIFs move
- **Videos** play right in the app, with a volume control that remembers how loud you like it
- **Turns** photos and videos by 90 degrees to the left or right, without changing the files
- Moves, copies, renames and deletes, with a JPEG and its RAW file always together. Deleted files go to the Recycle Bin, and Ctrl+Z takes a move back
- Finds photos by name or film simulation, and shows the full recipe: dynamic range, grain, white balance, tone curve and more
- Starts in a fraction of a second. The app is written in Rust and takes about 3 MB, plus 39 MB for what recognizes faces

## Install

You need a PC with Windows 11. Windows 10 (version 2004 or later) should work too, but hasn't been tried.

1. **[Download the setup](../../releases/latest/download/GalleryPlusSetup.exe)**. It is one file named GalleryPlusSetup, about 40 MB.
2. Open it from your browser's list of downloads, or from your **Downloads** folder.
3. Choose **Install**. If you don't want a shortcut on your desktop, untick the box first.
   The recommended folder suits most people. To install somewhere else, on another drive for example, choose **Change** first.
4. Choose **Open Gallery+**.

<img src="docs/setup.png" width="49%" alt="The first page of the setup, with the folder to install to, a box for a desktop shortcut and a button to install"> <img src="docs/setup-done.png" width="49%" alt="The last page, with a button to open the app">

That's all. There is nothing else to download or set up.

### Open every photo with Gallery+

A double click on a photo in File Explorer can open it in Gallery+, large and with the rest of its folder around it. Windows only lets you decide that yourself:

1. Right-click any photo in Gallery+ and choose **Always open photos with Gallery+**. Windows' settings open.
   You can also go to **Settings > Apps > Default apps > Gallery+**.
2. Click a kind of file, such as **.jpg**, and choose **Gallery+**. Do the same for the other kinds you use, such as .png or .heic.

If Gallery+ is open already, the photo opens in that window.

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

- **To update,** choose **Update** when the app offers a new version. It closes for a moment and opens again by itself. It only looks when it opens.
  If you choose **Later**, a **New update** button waits in the side bar. Version 0.1.0 can't do this yet, so from there
  [download the setup](../../releases/latest/download/GalleryPlusSetup.exe) once more and open it. It finds the app wherever you installed it.
- **Your favorites and albums stay.** They are kept apart from the app, and no update touches them.
- **To move the app to another folder,** open the setup, choose **Change**, pick the folder and choose **Move**.
- **To remove the app,** open Windows' **Settings > Apps > Installed apps** and find Gallery+. Your photos and videos stay, and so does what the
  app remembers, such as your favorites, albums and people, unless you tick the box that deletes it.

## Favorites

![All favorites on one page](docs/favorites.png)

Click the heart on a photo, or press F. **Favorites** in the side bar shows them all, wherever they are, and every folder says how many are inside.

- A JPEG and its RAW file are one favorite.
- Hearts go along when you rename or move photos or folders in the app. If another program moved a photo, it gets its heart back
  when you open the folder it is in now.
- They are kept in `%LOCALAPPDATA%\GalleryPlus\favorites.json`. The app also keeps the state before the last change, and one for each of the last ten days
  you changed something, in the `backup` folder beside it. If the file is ever damaged or gone, the app goes on with the last good one by itself.

## Albums

![An album with all its photos selected, ready to be dragged into another program](docs/album.png)

An album is a folder that only exists in Gallery+. It remembers which photos belong together, wherever they are, and takes no space on your disk.

1. Select photos in a folder or among your favorites, and click **Add to album**. Choose an album or **New album**.
   You can also press A, or drag photos onto an album in the side bar.
2. Open the album in the side bar. To share it, click **Select all** and drag the photos into another program, such as the page in your browser
   where you want to upload them. Ctrl+C copies them instead.

- Only the photos you see are handed over, without their RAW files, because most websites don't take those.
- The Delete key takes a photo out of the album, and Ctrl+Z puts it back. The file isn't touched.
- Drag an album up or down in the side bar to change the order.
- Right-click an album to rename or delete it. Its photos stay where they are.
- Like hearts, albums follow photos that you rename or move. They are kept in the `albums` folder beside the favorites, with backups of their own.

## People

Open **People** in the side bar, right below the favorites, and click **Find people**. The app then goes through the photos in Pictures, Desktop and Downloads,
in your pinned folders and in the folder that is open. That takes a while the first time, and you can go on using the app. Later it only looks at new photos.

- Whoever is in at least 3 photos shows up. Open somebody to see all photos they are in, and give them a name with **Add a name**. Those with a name come first.
- Everybody is shown with the newest photo they are in. To choose another one, right-click it among their photos and choose **Change cover image**.
  Then drag it into place in the circle, and zoom with the slider or the mouse wheel.
- If somebody is there twice, give both the same name. The app asks, and then puts them together.
- If a photo is with the wrong person, right-click it and choose **Not this person**.
- To leave somebody out, right-click them and choose **Hide this person**. The **Folders** button shows them again.
- With the **Folders** button you also choose which folders are looked through, and make the app forget all people.
- Only faces that can be made out clearly count. Those that are blurred, very dark, very small or seen from the side are left out if it isn't certain whose they are.
- Drawings, games and pictures of programs are mostly left out.

Finding and recognizing faces happens on your PC, without the internet. What the app knows about faces is kept in `people.json` and `faces.bin` beside the favorites, and is sent nowhere.

## Hide folders

There are two ways, both with a right click on a folder. The files always stay where they are.

| | Hide | Add to secure folders |
| --- | --- | --- |
| Made for | Folders that are only in the way, such as the pictures of a game | Photos that others shouldn't come across |
| In the side bar | Stays in its place, but dimmed, and can't be opened | Gone. They are all behind **Secure folders** and your PIN |
| Among your photos, in **With subfolders**, favorites, albums and people | Not shown, and neither is anything inside | Not shown, and neither is anything inside |
| To bring it back | Right-click it in the side bar and choose **Unhide** | Right-click it in **Secure folders** and choose **Take out of secure folders** |

You choose the PIN, 4 to 12 digits, with your first secure folder. As long as a secure folder is open, the app doesn't ask for it again.
After you leave it, minimize the window or close the app, you can come back for 2 minutes without the PIN. **Lock** closes the secure folders at once.

**The PIN hides folders in Gallery+, it doesn't lock the files.** Anybody who uses your Windows account can still open them in File Explorer or another program.
For photos that nobody else may ever see, use a program that encrypts them.

If you forget the PIN, close the app and delete `secure.json` in `%LOCALAPPDATA%\GalleryPlus`. Your secure folders are then normal folders again, and you can choose a new PIN.

## Look closer

![A photo in the large view, with buttons to turn it](docs/large.png)

- **Look:** double-click a photo to open it large. Roll the mouse wheel to zoom in and out where the mouse points,
  or double-click the photo to zoom in on that spot. Drag to look around, or to slide to the next one when you aren't zoomed in.
- **Turn:** use the round arrows, or press R for right and Shift+R for left. The app remembers it. Other programs still show the photo as it was,
  because the file itself isn't changed.
- **Full screen:** press F11, or use the button with the four corners. The buttons go away when the mouse is still. Esc goes back into the window.
- **Slideshow:** press S. Every photo stays for four seconds, and videos play to their end. Space stays with the photo you see.
- **Sound:** the slider beside the video sets how loud it is, and a click on the speaker switches the sound off and on.

![A video with its sound control](docs/video.png)

### Keys and mouse

| Key | Action |
| --- | --- |
| Arrow keys | Move between photos |
| Enter, or double click | Open or close the large view |
| F | Add or remove a heart |
| A | Add to an album |
| R, Shift+R | Turn right or left |
| F11 | Full screen, and back |
| S | Start or stop a slideshow |
| +, -, 0 | Zoom in, zoom out, or show the whole photo in the large view |
| Space | Select or unselect, or play a video in the large view |
| Up, Down, M | Louder, quieter, or no sound while a video is open |
| Ctrl+A, Ctrl+click, Shift+click | Select everything shown, one more, or a range |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut and paste files, also to and from File Explorer |
| F2, Delete, Ctrl+Z | Rename, delete, take back. In an album, Delete only takes the photo out of it |
| Ctrl+F | Search by name or film simulation |
| Ctrl+Shift+N | New folder |
| Alt+Left, Alt+Right, Alt+Up | Back, forward, one folder up |
| Right click | Everything that can be done with a photo or folder. This is also how folders are pinned and hidden |
| Drag | Move photos to a folder, or hold Ctrl to copy them. Dropped on an album, they are added to it. They can also be dragged to other programs |

## If something doesn't work

| What you see | What to do |
| --- | --- |
| "Windows can't play this video here" | Install *HEVC Video Extensions* from the Microsoft Store. Windows needs it for videos from newer cameras |
| A HEIF or RAW photo has no picture | Install *HEIF Image Extensions* or *Raw Image Extension* from the Microsoft Store |
| A favorite or a photo of an album is missing | It may be on a drive that isn't connected. It comes back with the drive. Photos in hidden and secure folders aren't shown there, either |

The app writes problems down in `%LOCALAPPDATA%\GalleryPlus\log.txt`. If you attach it to an issue, read through it first.

## Privacy

No account, no ads, no tracking. When the app opens, it asks GitHub once whether there is a newer version, and downloads it only if you say so.
It tells GitHub only its own name and version, and nothing about you or your photos. The app doesn't use the internet for anything else, not even to recognize faces.
Everything it remembers stays in that one folder on your PC.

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
| `models` | The two neural networks that find and recognize faces |

There is no framework underneath. The app draws its window with Direct2D, lets Windows decode the pictures, play the videos and run the neural networks, and uses one package,
[windows](https://github.com/microsoft/windows-rs), to reach them.

## Credits

The look comes from [Fuji Desktop](https://github.com/BugKillR/fuji-desktop), an app that imports photos from Fujifilm cameras. The typeface is [Geist](https://github.com/vercel/geist-font)
and the icons are from [Lucide](https://lucide.dev). Faces are found by [YuNet](https://github.com/opencv/opencv_zoo/tree/main/models/face_detection_yunet)
and recognized by [SFace](https://github.com/opencv/opencv_zoo/tree/main/models/face_recognition_sface), both from the OpenCV Zoo. Their licenses are in [THIRD-PARTY.txt](THIRD-PARTY.txt). The landscapes in the pictures above are drawn by the checks.

## License

[MIT](LICENSE). FUJIFILM and the names of its cameras and film simulations are trademarks of FUJIFILM Corporation, and are
used here only to say what the app shows. Gallery+ is not made, approved or supported by Fujifilm.
