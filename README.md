Give a slow or simple piece of work to the owner's computer, and read a short answer.

    python3 ask.py alive
    python3 ask.py tests    [--crates C...] [--tests WORD...]     nextest, Windows
    python3 ask.py lint                                           fmt and clippy 1.101
    python3 ask.py gates                                          every scripts/check-*.py
    python3 ask.py sabotage --plans NAME...                       scripts/sabotage/NAME.json
    python3 ask.py qwen     --prompt TEXT|@FILE [--files F...] [--diff BASE] [--most N]
    python3 ask.py draft    --prompt TEXT|@FILE --files F... --crates C... --tests W... [--tries N]
    python3 ask.py wait     ID... [--minutes N]

Every kind but `alive` and `wait` works on --commit (default HEAD), which must be
pushed first. It prints an id and returns at once; add --minutes N to wait for the
answer. A draft's patch is written to ID.patch here, to be read before `git apply`.

This branch is public, and so are the answers: nothing private in a prompt.
