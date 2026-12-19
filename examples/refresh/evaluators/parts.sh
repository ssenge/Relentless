#!/bin/sh
# Met when both parts exist and are not empty.
for u in U1 U2; do
  [ -s "parts/$u.txt" ] || { echo "{\"met\": false, \"rationale\": \"parts/$u.txt is missing\"}"; exit 0; }
done
echo '{"met": true, "rationale": "both parts written"}'
