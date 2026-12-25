export type Page = { slug: string; icon: string; title: string; about: string }

export const GROUPS: { name: string; pages: Page[] }[] = [
  {
    name: 'Using it',
    pages: [
      { slug: 'index', icon: 'flag', title: 'Start here', about: 'What Komado is, how these pages are written, and the whole of it in five minutes.' },
      { slug: 'install', icon: 'download', title: 'Install', about: 'Getting Komado onto Windows, Linux, macOS and Android, and what each of them needs.' },
      { slug: 'features', icon: 'star', title: 'Everything it does', about: 'Watching, reading, listening, keeping and finding, with the keys that do it.' },
      { slug: 'sources', icon: 'puzzle', title: 'Sources and extensions', about: 'Where titles come from, how to add more, and what to look at before you do.' },
      { slug: 'together', icon: 'users', title: 'Being together', about: 'Starting a party, joining one, and what the people in it can do.' },
    ],
  },
  {
    name: 'How it works',
    pages: [
      { slug: 'architecture', icon: 'layers', title: 'Architecture', about: 'The parts of Komado, which of them talk to each other, and what happens after a click.' },
      { slug: 'look', icon: 'palette', title: 'The look', about: 'Waves made of three colours, corners made of steps, and a palette worked out from a cover.' },
      { slug: 'pictures', icon: 'square', title: 'Frames and pictures', about: 'How the window is drawn, and how thousands of covers fit into 48 MB.' },
      { slug: 'host', icon: 'flask-conical', title: 'The extension host', about: 'How a Rust app runs extensions written for Android, in a process of their own.' },
      { slug: 'video', icon: 'play', title: 'Video', about: 'From an episode to moving pictures: servers, mpv, subtitles and the picture over the seek bar.' },
      { slug: 'party', icon: 'message', title: 'Parties and sync', about: 'Eight characters that become a key, players that fall into step, and voices without a server.' },
      { slug: 'voice', icon: 'headphones', title: 'Reading aloud', about: 'How a chapter becomes sentences, sentences become sounds, and sounds become a voice.' },
      { slug: 'search', icon: 'search', title: 'Search', about: 'Finding a title you cannot spell, and a scene you only half remember.' },
      { slug: 'storage', icon: 'save', title: 'Storage', about: 'The database, undo, downloads, backups, and what happens when the power goes.' },
      { slug: 'sync', icon: 'refresh-cw', title: 'Lists and trackers', about: 'Keeping a library and an AniList list alike within thirty questions a minute.' },
      { slug: 'updates', icon: 'rotate-ccw', title: 'Updating itself', about: 'How a running program replaces itself, and gets back up when that fails.' },
      { slug: 'security', icon: 'shield-check', title: 'Security', about: 'What Komado trusts, what it checks, what leaves your device, and what it does not protect.' },
    ],
  },
  {
    name: 'Reference',
    pages: [
      { slug: 'crates', icon: 'library', title: 'Every crate, explained', about: 'The libraries Komado stands on: what each one does, and why it is there.' },
      { slug: 'modules', icon: 'folder-open', title: 'Map of the code', about: 'Which file does what, and where to start reading.' },
      { slug: 'building', icon: 'settings', title: 'Building and testing', about: 'What happens between a push and a release, on machines that are not yours.' },
      { slug: 'words', icon: 'book-open', title: 'Words', about: 'Every technical word in these pages, in one plain sentence each.' },
    ],
  },
]
