#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors
#
# A stand-in for the Claude Code CLI, for the window's assistant smoke run
# (`concat --smoke-assistant <this file>`): it spends nothing of anyone's
# plan and needs no network.
#
# `fake-claude.sh auth status` answers signed in. Started any other way -
# as the assistant starts the CLI, with stream-json in and out - it reads
# the messages it is sent, a line each, and answers each with the next turn
# of a transcript the real CLI wrote: the lines of the fixture up to and
# including its next `result`. The first message gets the first turn, and
# so on. Its input closing ends it, as it ends the real one.
#
# The transcript is fixtures/multi-turn.jsonl beside this file, or the file
# CONCAT_FAKE_CLAUDE_FIXTURE names.

if [ "$1" = "auth" ]; then
    echo '{"loggedIn": true, "authMethod": "claude.ai"}'
    exit 0
fi

fixture="${CONCAT_FAKE_CLAUDE_FIXTURE:-$(dirname "$0")/fixtures/multi-turn.jsonl}"
turn=0
while IFS= read -r _message; do
    turn=$((turn + 1))
    awk -v want="$turn" '
        BEGIN { at = 1 }
        { if (at == want) print }
        /"type":"result"/ { at++ }
    ' "$fixture"
done
