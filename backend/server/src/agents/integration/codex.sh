#!/bin/sh
# Test-only app-server. Read one answer from a private fixture and never use a network.
set -eu
test "$1" = app-server
test "$2" = --stdio
test "$CODEX_HOME" = "$HOME/.codex"
fixture=${0%/*}

request() {
    IFS= read -r line || exit 0
    printf '%s\n' "$line" >> "$fixture/calls"
    case "$line" in
        *"\"method\":\"$1\""*) ;;
        *"\"method\":\"${2:-$1}\""*) ;;
        *) exit 1 ;;
    esac
}

request initialize
printf '{"id":1,"result":{"userAgent":"fixture/1.0","codexHome":"%s"}}\n' "$CODEX_HOME"
request initialized
request account/read
echo '{"id":2,"result":{"account":{"type":"chatgpt"},"userId":"fixture-account"}}'
request model/list
echo '{"id":3,"result":{"data":[{"model":"gpt-6.1-sol","displayName":"Sol","supportedReasoningEfforts":[{"reasoningEffort":"high"}]}]}}'
request thread/start thread/resume
thread="fixture-thread-$$"
case "$line" in
    *'"method":"thread/resume"'*)
        tail=${line#*'"threadId":"'}
        thread=${tail%%'"'*}
        case "$thread" in fixture-thread-[0-9]*) ;; *) exit 1 ;; esac
        ;;
esac
printf '{"id":4,"result":{"thread":{"id":"%s","status":{"type":"idle"}},"cwd":"%s","sandbox":{"type":"readOnly","networkAccess":false},"approvalPolicy":"never","model":"gpt-6.1-sol","reasoningEffort":"high"}}\n' "$thread" "$PWD"
request turn/start
echo '{"id":5,"result":{"turn":{"id":"fixture-turn","status":"inProgress"}}}'
if test -f "$fixture/disconnect"; then
    exit 0
fi
if test -f "$fixture/hold"; then
    : >"$fixture/started"
    request turn/interrupt
    echo '{"id":6,"result":{}}'
    printf '{"method":"turn/completed","params":{"threadId":"%s","turn":{"id":"fixture-turn","status":"interrupted"}}}\n' "$thread"
    exit 0
fi
answer=$(cat "$fixture/answer")
printf '{"method":"turn/completed","params":{"threadId":"%s","turn":{"id":"fixture-turn","status":"completed","items":[{"type":"agentMessage","text":%s}]}}}\n' "$thread" "$answer"
