# Security

## Reporting a vulnerability

Please report security problems privately through GitHub's private vulnerability reporting:
open the repository's **Security** tab and choose **Report a vulnerability**
(<https://github.com/bbonsen/Numera/security/advisories/new>). Do not open a public issue for
them.

Say what is affected (version, operating system, desktop app, `numera web`, the CLI or the MCP
server), how to reproduce it, and what an attacker could do with it. You will get an answer in
the report. A fix is released as soon as it is ready, and the advisory names you unless you
prefer otherwise.

## Supported versions

Only the latest release gets security fixes. Builds from `main` get them first.

## What Numera protects against

Numera runs code: notebooks, scripts and models are programs. Opening a file is safe, running
one is like running any other program you download.

- **Files from elsewhere.** Opening a notebook or model never runs it: a model's `init` code
  and parameter expressions are not evaluated when it opens. Files from outside your own folders
  (Downloads, mail attachments, temporary folders, removable drives and network shares, and on
  Windows files marked as downloaded from the internet) show their content but run nothing until
  you confirm, once per file.
- **Links and pages.** Links in notebooks may only point to `http`, `https`, `mailto` or a
  relative address, and open in your system browser. The app and `numera web` send a Content
  Security Policy that allows no scripts from other sites.
- **`numera web`** listens on `127.0.0.1` only and needs the random token in its address.
- **The AI assistant** asks before it runs code (or once per conversation, if you allow that),
  shows the code it wants to run, sends your API key only to the address you configured, refuses
  plain `http` to anything but your own computer, and forgets the key when that address changes.
- **Live data connections** (MQTT, HTTP, serial, UDP, CAN) are stored in `connections.json`
  in Numera's settings folder, readable by you only; a model holds only a connection's name.
  Passwords and tokens are never shown again and never go into a model, notebook, export, log or
  error message, and a changed address forgets them. Opening a model never connects: before a
  run Numera shows what it will read and write, and reading and writing are allowed separately.
  A model from elsewhere connects to nothing until you trust it. `mqtts://` and `https://` use
  TLS (rustls) with the certificate and host name always checked, against the system's trust
  store or a CA file given for the connection; Numera warns before a password goes unencrypted
  over plain `mqtt://` or `http://` to another computer.
- **The MCP server** runs code that the connected assistant sends; give it only to assistants
  you trust. Each call has a time limit.

Reports about any of these are welcome, as are reports about anything else.
