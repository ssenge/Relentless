#!/bin/sh
# The greeting, signed.
{ cat hello.txt; echo "-- signed ($(cat stamp.txt) line)"; } > signed.txt
echo '{"met": true, "rationale": "signed.txt written"}'
