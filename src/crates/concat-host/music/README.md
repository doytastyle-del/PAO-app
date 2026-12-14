# The Music library

`manifest.json` lists the tracks of the Audio page's **Music library**
(Kho nhạc): instrumental music, without words, picked for the background of
a seller's video, by mood - Upbeat, Playful, Electronic, Groove.

The files are not in the app. Each track is downloaded the first time it is
heard or laid down, from the addresses in its `urls`, tried in order, and
kept only when its bytes match `sha256`; see `concat_host::sounds`.

## Where they come from

Every track is from [FreePD](https://freepd.com) (closed in 2025), whose
music was released into the public domain under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/): free to use,
change and pass on, commercially too, with no credit owed. Two public
mirrors keep it, byte for byte the same:

- [0lhi/FreePD](https://github.com/0lhi/FreePD) (branch `stream`, CC0-1.0),
  by FreePD's genre folders - the first address of each track;
- [SoundSafari/CC0-1.0-Music](https://github.com/SoundSafari/CC0-1.0-Music)
  (`freepd.com/`, CC0-1.0) - the second. Only that folder is used: the
  repository's other folders gather music under other licences.

## How they were picked

From FreePD's Upbeat, Comedy, Electronic, World and Miscellaneous folders,
the cheerful titles; nothing dark, sad or eerie, nothing named for a song
with words. Each was then heard through PAO's own speech recogniser (voice
activity detection and Whisper), and a track in which it heard anything
like words - beyond the stock phrases Whisper makes up over music - was
left out, as were the slow, lounge ones. `bars` is the envelope its card draws, sixty-four peaks read from
the file. Same rules as the built-in sounds: CC0 only, no Pixabay or Mixkit.
