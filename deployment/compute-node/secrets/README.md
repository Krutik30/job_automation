Put the worker secret here as a file named `worker_secret` (one line, no
quotes). It is shown once when an administrator creates or re-keys the
worker in Operations → Configuration → Worker credentials.

Linux: `chmod 700 secrets && chmod 644 secrets/worker_secret` — the
directory keeps other users out, and the container user can read the file.

Never commit this file. `.gitignore` excludes everything here except this
README.
