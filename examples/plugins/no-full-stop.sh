#!/bin/sh
# Leaves out the full stop at the very end, for chats. "..." stays.

sed '$ s/\([^.]\)\.[[:space:]]*$/\1/'
