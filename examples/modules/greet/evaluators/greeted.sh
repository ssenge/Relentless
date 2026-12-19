#!/bin/sh
# Met when hello.txt says hello.
if grep -qi hello hello.txt 2>/dev/null; then
  echo '{"met": true, "rationale": "hello.txt says hello"}'
else
  echo '{"met": false, "rationale": "hello.txt does not say hello"}'
fi
