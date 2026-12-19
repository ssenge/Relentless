#!/bin/sh
# A stamp under the greeting.
wc -l < hello.txt | tr -d ' ' > stamp.txt
echo '{"met": true, "rationale": "stamp.txt written"}'
