#!/bin/sh
# The caller's own condition, added to greet.hello's postcondition through its slot: the greeting says please.
if grep -qi please hello.txt 2>/dev/null; then
  echo '{"met": true, "rationale": "hello.txt says please"}'
else
  echo '{"met": false, "rationale": "hello.txt does not say please"}'
fi
