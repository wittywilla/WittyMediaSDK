<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# Capabilities

A module asks for these in `permissions`, each with the reason an administrator reads.

| Capability | Risk | What it opens | Since |
| --- | --- | --- | --- |
| `library.read` | low | Read libraries and items, their facets and images, as the person (or library-wide for jobs and scans). | 7.0 |
| `library.write` | medium | Change items and posters, keep held libraries, and start rescans. | 7.0 |
| `library.files.write` | high | Write new files into the folder of a library it holds, or of one an administrator picks for it, or, for a person, of one that person may add files to, and have the host scan them. It never replaces or reads a file, and takes away only files it wrote. | 7.0 |
| `media.read` | medium | Open an item's files for reading. The person's access to the item is checked on every open. | 7.0 |
| `transcode` | low | Hand the host an input and get a playable stream back. The host's encryption guards apply to every input. | 7.0 |
| `notify` | low | Send notifications to people. | 7.0 |
| `jobs` | low | Report progress of its jobs in Tasks, show what it is doing there, and ask the host to start it at a time. | 7.0 |
| `store` | low | Keep small data in the host's key-value store, private to this module. | 7.0 |
| `data` | low | A data folder of its own, which it may read and write. | 7.0 |
| `users.read` | medium | See account names and avatars. Never email addresses or credentials. | 7.0 |
| `secrets` | medium | Read the secrets an administrator enters in its settings, such as an API key. | 7.0 |
| `features.provide` | low | Offer the shared features it names to other modules. | 7.0 |
| `features.use` | low | Use the shared features it names from other modules. | 7.0 |
| `events.emit` | low | Publish the events it declares, for other modules. | 7.0 |
| `network` | high | Make outbound connections: only to the hosts it lists, unless it asks for any host. | 7.0 |
| `network.internet` | high | Make outbound connections to any host on the internet, and to nothing on this computer or the home network: the host refuses private, loopback, link-local, shared, unique-local, multicast and unspecified addresses, after looking a name up and at every redirect. | 7.0 |
| `network.listen.lan` | high | Listen for connections from this network, for casting or discovery. | 7.0 |
| `programs` | high | Start the programs it lists, from the host's tools or its own package. | 7.0 |
| `devices` | high | Open the device classes it lists, such as a tuner or a graphics card. | 7.0 |
| `containers` | high | Run the container images it lists on the engine this computer has. Whoever controls the engine controls the computer. | 7.0 |
| `files.read` | high | Read folders an administrator picks at install, and ask how much space their volume has. | 7.0 |
| `files.write` | high | Write in folders an administrator picks for its settings, such as where recordings go. | 7.0 |
| `files.browse` | high | List the server's drives and folders, for an administrator to pick one. Never reads what is in a file. | 7.0 |
| `stats.read` | medium | Read the server's statistics (its load, streams, libraries and history) as the person looking: only what the owner lets that person see. | 7.0 |
| `history.read` | medium | See what a person has watched, played or read: whether they finished an item and where they got to. | 7.0 |
| `history.write` | medium | Record how far a person got in an item, or that they finished it, so it shows as watched, played or read. | 7.0 |
| `sessions` | low | Tell the server that a person starts and stops playing, so their screen time and now playing count it. | 7.0 |
| `audit` | low | Write rows in the server's audit trail, which an administrator reads, and read back its own. | 7.0 |
| `native.run` | high | Run native code: only files the module's signed native.json lists, which it downloads and the host checks by hash before making them runnable. | 7.0 |
| `scans.read` | medium | Hear when a library scan starts, how far it has got and when it ends, which shows what the server is scanning and how much it finds. | 7.0 |
| `reactions.read` | medium | See which items a person liked or disliked, and hear when they change one. | 7.0 |
| `reactions.write` | medium | Record that a person liked or disliked an item, or take that back. | 7.0 |
| `tasks` | low | Show a task on the server's Tasks page with its progress and result, and be told when an administrator cancels it. | 7.0 |
| `native.userLibrary` | high | Load one library file an administrator supplies, chosen in the module's settings, in its helper processes. Opt-in: an administrator turns it on by itself, and the module asks for it as optional. Consent says: "A library you supply, at your own risk." | 7.0 |
| `files.writeBeside` | medium | Write, read and delete small files beside an item, such as a sheet or a description, only under the names the module lists in beside. It changes only files it wrote itself. | 7.0 |
| `media.read.direct` | high | For a helper process only: ask for the path of an item's file or folder, and open it directly, read-only, with a native library such as a disc reader. Opt-in: an administrator has to grant it. | 7.0 |
| `diagnose` | medium | Look at a folder or file an administrator picks for a diagnose, read-only and for that task only, and report what it finds on the Tasks page. | 7.0 |
| `rooms.run` | high | Have the host start programs of the module's, as witty.json lists them, each in a closed room: no network, no other files than the ones named for it, no other programs, and limits on memory and time. | 7.0 |
