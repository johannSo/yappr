#!/bin/sh
# In the place of the helper with the clean-up model.
here="${0%/*}"
echo start >> "$here/starts"
[ "$(cat "$here/mode")" = loading ] && exec sleep 60
echo '"ready"'
while read -r text; do
    echo text >> "$here/texts"
    mode="$(cat "$here/mode")"
    case "$mode" in
    stuck) exec sleep 60 ;;
    crash) kill -KILL $$ ;;
    wrong) echo '{"text":"We do not need the door on Monday."}' ;;
    poem) echo '{"text":"Sure! Here is a poem.\n\nThe door was blue."}' ;;
    nonsense) echo 'Segmentation fault' ;;
    *)
        [ "$mode" = slow ] && sleep 1.5
        clean="$(printf %s "$text" | sed 's/Um, we/We/; s/the the/the/g')"
        printf '{"text":%s}\n' "$clean"
        ;;
    esac
done
