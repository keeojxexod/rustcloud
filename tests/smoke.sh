#!/usr/bin/env bash
# Smoke tests for the fake Nextcloud server. Run: ./tests/smoke.sh [BASE_URL]
# Requires a running server (cargo run) and curl. User demo/demo.
set -u
BASE="${1:-http://127.0.0.1:8080}"
AUTH="demo:@8F8hy234!!!"
DAV="$BASE/remote.php/dav/files/demo"
PASS=0; FAIL=0

check() { # check <name> <expected> <actual>
  if [ "$2" = "$3" ]; then PASS=$((PASS+1)); echo "ok   $1"
  else FAIL=$((FAIL+1)); echo "FAIL $1: expected '$2', got '$3'"; fi
}
code() { curl -s -o /dev/null -w '%{http_code}' "$@"; }

# --- basic endpoints
check "status.php" 200 "$(code $BASE/status.php)"
check "capabilities" 200 "$(code -u $AUTH $BASE/ocs/v1.php/cloud/capabilities)"
check "ocs user v2" 200 "$(code -u $AUTH $BASE/ocs/v2.php/cloud/user)"
check "notifications 200" 200 "$(code -u $AUTH $BASE/ocs/v2.php/apps/notifications/api/v2/notifications)"
check "heartbeat 204" 204 "$(code $BASE/index.php/204)"
check "avatar 200 png" "200 image/png" "$(curl -s -o /dev/null -w '%{http_code} %{content_type}' -u $AUTH $BASE/remote.php/dav/avatars/demo/128.png)"

# --- authorization
check "unauthorized propfind" 401 "$(code -X PROPFIND $DAV/)"
check "bad password" 401 "$(code -u demo:WRONG -X PROPFIND $DAV/)"

# --- webdav alias /remote.php/webdav
check "webdav alias propfind" 207 "$(code -u $AUTH -X PROPFIND -H 'Depth: 0' $BASE/remote.php/webdav/)"

# --- CRUD
rm -rf "$DAV smoke-tst" 2>/dev/null; true
echo "hello smoke" | curl -s -o /dev/null -u $AUTH -T - $DAV/smoke-tst-dir/x.txt 2>/dev/null
curl -s -o /dev/null -u $AUTH -X DELETE $DAV/smoke/
check "mkcol" 201 "$(code -u $AUTH -X MKCOL $DAV/smoke)"
check "put" 201 "$(printf 'line1\nline2\nline3\n' | curl -s -o /dev/null -w '%{http_code}' -u $AUTH -T - $DAV/smoke/range.bin)"
check "get" "line1 line2 line3" "$(curl -s -u $AUTH $DAV/smoke/range.bin | tr '\n' ' ' | sed 's/ $//')"
check "propfind depth1" 207 "$(code -u $AUTH -X PROPFIND -H 'Depth: 1' $DAV/smoke)"
check "propfind depth0 single" 1 "$(curl -s -u $AUTH -X PROPFIND $DAV/smoke | grep -o '<d:response>' | wc -l)"
check "href full path" "/remote.php/dav/files/demo/smoke/" "$(curl -s -u $AUTH -X PROPFIND $DAV/smoke | grep -o '<d:href>[^<]*' | head -1 | cut -d'>' -f2)"
check "dir href trailing slash" "/remote.php/dav/files/demo/smoke/" "$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' $DAV/smoke/ | grep -o '<d:href>[^<]*' | head -1 | cut -d'>' -f2)"
check "dir has etag" yes "$(curl -s -u $AUTH -X PROPFIND $DAV/smoke | grep -q getetag && echo yes || echo no)"

# --- MOVE / COPY / DELETE
echo "move me" | curl -s -o /dev/null -u $AUTH -T - $DAV/smoke/m.txt
check "move" 201 "$(code -u $AUTH -X MOVE -H "Destination: $DAV/smoke/m2.txt" $DAV/smoke/m.txt)"
check "moved content" "move me" "$(curl -s -u $AUTH $DAV/smoke/m2.txt)"
echo "move me" | curl -s -o /dev/null -u $AUTH -T - $DAV/smoke/m.txt
check "move overwrite F -> 412" 412 "$(code -u $AUTH -X MOVE -H "Destination: $DAV/smoke/m2.txt" -H 'Overwrite: F' $DAV/smoke/m.txt)"
check "copy" 201 "$(code -u $AUTH -X COPY -H "Destination: $DAV/smoke/m3.txt" $DAV/smoke/m2.txt)"
check "copy content" "move me" "$(curl -s -u $AUTH $DAV/smoke/m3.txt)"
check "delete file" 204 "$(code -u $AUTH -X DELETE $DAV/smoke/m3.txt)"
check "delete missing" 404 "$(code -u $AUTH -X DELETE $DAV/smoke/m3.txt)"

# --- Range (resumable downloads)
FULL=$(curl -s -u $AUTH $DAV/smoke/range.bin)
check "range a-b" "line2" "$(curl -s -u $AUTH -H 'Range: bytes=6-11' $DAV/smoke/range.bin)"
check "range a-" "$(printf 'line2\nline3\n')" "$(curl -s -u $AUTH -H 'Range: bytes=6-' $DAV/smoke/range.bin)"
check "range suffix -N" "$(printf 'line3\n')" "$(curl -s -u $AUTH -H 'Range: bytes=-6' $DAV/smoke/range.bin)"
check "range 206 + content-range" "206 bytes 6-11/18" \
  "$(curl -s -o /dev/null -w '%{http_code}' -u $AUTH -H 'Range: bytes=6-11' $DAV/smoke/range.bin) $(curl -s -D - -o /dev/null -u $AUTH -H 'Range: bytes=6-11' $DAV/smoke/range.bin | grep -i '^content-range' | cut -d' ' -f2- | tr -d '
')"
check "accept-ranges" bytes "$(curl -s -D - -o /dev/null -u $AUTH $DAV/smoke/range.bin | grep -i accept-ranges | awk '{print $2}' | tr -d '\r')"
check "range invalid ignored -> 200" 200 "$(code -u $AUTH -H 'Range: bytes=999-' $DAV/smoke/range.bin)"

# --- ETag changes on write
E1=$(curl -s -u $AUTH -X PROPFIND $DAV/smoke/range.bin | grep -o '<d:getetag>[^<]*' | cut -d'>' -f2)
printf 'changed content\n' | curl -s -o /dev/null -u $AUTH -T - $DAV/smoke/range.bin
E2=$(curl -s -u $AUTH -X PROPFIND $DAV/smoke/range.bin | grep -o '<d:getetag>[^<]*' | cut -d'>' -f2)
check "etag changes on write" changed "$([ "$E1" != "$E2" ] && echo changed || echo same)"

# --- If-Match (conflicts)
printf 'ifmatch v1
' | curl -s -o /dev/null -u $AUTH -T - $DAV/smoke/im.txt
ET=$(curl -s -u $AUTH -X PROPFIND $DAV/smoke/im.txt | grep -o '<d:getetag>[^<]*' | cut -d'>' -f2)
check "if-match correct -> 204 (overwrite)" 204 "$(printf 'ifmatch v2
' | curl -s -o /dev/null -w '%{http_code}' -u $AUTH -T - -H "If-Match: $ET" $DAV/smoke/im.txt)"
check "if-match stale -> 412" 412 "$(printf 'ifmatch v3
' | curl -s -o /dev/null -w '%{http_code}' -u $AUTH -T - -H "If-Match: $ET" $DAV/smoke/im.txt)"

# --- X-OC-MTime
MT=$(printf 'mtime test
' | curl -s -D - -o /dev/null -u $AUTH -T - -H 'X-OC-MTime: 1700000001' $DAV/smoke/mt.txt | grep -i '^x-oc-mtime' | awk '{print $2}' | tr -d '
')
check "x-oc-mtime header" accepted "$MT"

# --- chunked upload
TID=$RANDOM$RANDOM
check "chunk mkcol" 201 "$(code -u $AUTH -X MKCOL "$BASE/remote.php/dav/uploads/demo/$TID")"
printf 'CHUNK-A' | curl -s -o /dev/null -u $AUTH -T - "$BASE/remote.php/dav/uploads/demo/$TID/00001"
printf 'CHUNK-B' | curl -s -o /dev/null -u $AUTH -T - "$BASE/remote.php/dav/uploads/demo/$TID/00002"
check "chunk propfind" "0 7 7" "$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' "$BASE/remote.php/dav/uploads/demo/$TID" | grep -o '<d:getcontentlength>[0-9]*' | grep -o '[0-9]*' | tr '
' ' ' | sed 's/ $//')"
check "chunk move" 201 "$(code -u $AUTH -X MOVE -H "Destination: $DAV/smoke/assembled.bin" "$BASE/remote.php/dav/uploads/demo/$TID/.file")"
check "chunk assembled" "CHUNK-ACHUNK-B" "$(curl -s -u $AUTH $DAV/smoke/assembled.bin)"
check "chunk temp cleaned" no "$([ -d "uploads/demo/$TID" ] && echo yes || echo no)"

# --- quota
Q=$(curl -s -u $AUTH "$BASE/ocs/v2.php/cloud/user?format=json" | grep -o '"used":[0-9]*' | cut -d: -f2)
check "quota used > 0" yes "$([ "${Q:-0}" -gt 0 ] 2>/dev/null && echo yes || echo no)"
QU=$(curl -s -u $AUTH -X PROPFIND $DAV/smoke | grep -o '<d:quota-used-bytes>[0-9]*' | grep -o '[0-9]*')
check "propfind quota used > 0" yes "$([ "${QU:-0}" -gt 0 ] 2>/dev/null && echo yes || echo no)"

# --- path traversal
check "traversal blocked" 400 "$(code -u $AUTH --path-as-is "$DAV/../../server.log")"

# --- notify_push websocket (python test with a file change)
if command -v python >/dev/null; then
  if python tests/ws_test.py ${BASE#http://} >/dev/null 2>&1; then
    PASS=$((PASS+1)); echo "ok   notify_push websocket"
  else
    FAIL=$((FAIL+1)); echo "FAIL notify_push websocket"
  fi
fi

# --- search
mkdir -p data/demo && echo x > data/demo/smokefile-xyz.txt
R=$(curl -s -u $AUTH "$BASE/ocs/v2.php/search/providers/files/search?term=smokefile-xyz&format=json" | grep -c smokefile-xyz)
check "search finds file" 1 "$R"
R=$(curl -s -u $AUTH "$BASE/ocs/v2.php/search/providers?format=json" | grep -c '"id":"files"')
check "search providers" 1 "$R"
rm -f data/demo/smokefile-xyz.txt

# --- navigation
R=$(curl -s -u $AUTH "$BASE/ocs/v2.php/core/navigation/apps?format=json" | grep -c '"id":"files"')
check "navigation apps files" 1 "$R"

# --- XML PROPFIND is valid (regression: a lost closing tag broke all clients)
curl -s -u $AUTH -X PROPFIND $DAV/ -H "Depth: 1" --data \
  '<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:getlastmodified/></d:prop></d:propfind>' \
  | python -c "import sys,xml.dom.minidom; xml.dom.minidom.parseString(sys.stdin.buffer.read())" 2>/dev/null
check "propfind xml well-formed" 0 $?


# ================= Regressions (bugs that already broke clients) =================

dir_etag() { curl -s -u $AUTH -X PROPFIND -H 'Depth: 0' "$1" | grep -o '<d:getetag>[^<]*' | head -1; }
REG=$DAV/regress-etag
curl -s -o /dev/null -u $AUTH -X DELETE $REG
curl -s -o /dev/null -u $AUTH -X MKCOL $REG
curl -s -o /dev/null -u $AUTH -X MKCOL $REG/sub
RE1=$(dir_etag $REG/sub)
printf 'v1\n' | curl -s -o /dev/null -u $AUTH -T - $REG/sub/f.txt
RE2=$(dir_etag $REG/sub)
printf 'v2\n' | curl -s -o /dev/null -u $AUTH -T - $REG/sub/f.txt
RE3=$(dir_etag $REG/sub)
RP1=$(dir_etag $REG)
printf 'v3\n' | curl -s -o /dev/null -u $AUTH -T - $REG/sub/f.txt
RP2=$(dir_etag $REG)
check "regress: dir etag changes on file create" changed "$([ "$RE1" != "$RE2" ] && echo changed || echo same)"
check "regress: dir etag changes on file overwrite" changed "$([ "$RE2" != "$RE3" ] && echo changed || echo same)"
check "regress: parent etag follows child write" changed "$([ "$RP1" != "$RP2" ] && echo changed || echo same)"
RB1=$(dir_etag $REG)
curl -s -o /dev/null -u $AUTH -X MKCOL $REG/newdir
RB2=$(dir_etag $REG)
check "regress: parent etag changes on MKCOL" changed "$([ "$RB1" != "$RB2" ] && echo changed || echo same)"
check "regress: new folder visible in listing" 1 "$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' $REG | grep -c 'newdir/')"
curl -s -o /dev/null -u $AUTH -X MKCOL $REG/mvdir
printf 'mv\n' | curl -s -o /dev/null -u $AUTH -T - $REG/mvdir/f.txt
RB3=$(dir_etag $REG)
curl -s -o /dev/null -u $AUTH -X MOVE -H "Destination: $REG/mvdir2" $REG/mvdir
RB4=$(dir_etag $REG)
check "regress: parent etag changes on dir MOVE" changed "$([ "$RB3" != "$RB4" ] && echo changed || echo same)"
check "regress: moved dir listable with contents" 1 "$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' $REG/mvdir2 | grep -c 'f.txt')"
RB5=$(dir_etag $REG)
curl -s -o /dev/null -u $AUTH -X DELETE $REG/mvdir2
RB6=$(dir_etag $REG)
check "regress: parent etag changes on dir DELETE" changed "$([ "$RB5" != "$RB6" ] && echo changed || echo same)"
check "regress: deleted dir gone from listing" 0 "$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' $REG | grep -c 'mvdir2/')"

printf 'trash me\n' | curl -s -o /dev/null -u $AUTH -T - $REG/t.txt
curl -s -o /dev/null -u $AUTH -X DELETE $REG/t.txt
check "regress: trashed file hidden from listing" 0 "$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' $REG | grep -c 't.txt')"
TE="/remote.php/$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' "$BASE/remote.php/dav/trashbin/demo/trash/" | grep -o 'dav/trashbin/demo/trash/t.txt.d[0-9-]*' | head -1)"
check "regress: trash entry listed" yes "$([ -n "$TE" ] && echo yes || echo no)"
check "regress: trash restore" 201 "$(code -u $AUTH -X MOVE -H "Destination: $REG/t.txt" "$BASE$TE")"
check "regress: restored content" "trash me" "$(curl -s -u $AUTH $REG/t.txt)"
curl -s -o /dev/null -u $AUTH -X DELETE $REG/t.txt
TE="/remote.php/$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' "$BASE/remote.php/dav/trashbin/demo/trash/" | grep -o 'dav/trashbin/demo/trash/t.txt.d[0-9-]*' | head -1)"
check "regress: trash purge" 204 "$(code -u $AUTH -X DELETE "$BASE$TE")"

printf 'ver1\n' | curl -s -o /dev/null -u $AUTH -T - $REG/v.txt
sleep 2
printf 'ver2\n' | curl -s -o /dev/null -u $AUTH -T - $REG/v.txt
sleep 2
printf 'ver3\n' | curl -s -o /dev/null -u $AUTH -T - $REG/v.txt
FID=$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 0' $REG/v.txt | grep -o '<oc:fileid>[0-9]*' | grep -o '[0-9]*')
check "regress: version fileid present" yes "$([ -n "$FID" ] && echo yes || echo no)"
VLIST=$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 1' "$BASE/remote.php/dav/versions/demo/versions/$FID/")
check "regress: versions listed >= 2" yes "$([ "$(echo "$VLIST" | grep -o "versions/$FID/[0-9]*" | sort -u | wc -l)" -ge 2 ] && echo yes || echo no)"
VT="/remote.php/$(echo "$VLIST" | grep -o "dav/versions/demo/versions/$FID/[0-9][0-9]*" | sort -u | head -1)"
check "regress: version content readable" ver1 "$(curl -s -u $AUTH "$BASE$VT" | tr -d '\n')"
check "regress: version restore" 204 "$(code -u $AUTH -X MOVE -H "Destination: $BASE/remote.php/dav/versions/demo/restore/target" "$BASE$VT")"
check "regress: restored file content" ver1 "$(curl -s -u $AUTH $REG/v.txt | tr -d '\n')"

sleep 1
ACT=$(curl -s -u $AUTH "$BASE/ocs/v2.php/apps/activity/api/v2/activity/all?format=json&limit=30")
check "regress: activity has file_created" yes "$(echo "$ACT" | grep -q file_created && echo yes || echo no)"
check "regress: activity has file_changed" yes "$(echo "$ACT" | grep -q file_changed && echo yes || echo no)"
check "regress: activity has file_deleted" yes "$(echo "$ACT" | grep -q file_deleted && echo yes || echo no)"
ACTF=$(curl -s -u $AUTH "$BASE/ocs/v2.php/apps/activity/api/v2/activity/all?format=json&object_id=$FID&object_type=files")
check "regress: activity per-file filter" yes "$(echo "$ACTF" | grep -q "v.txt" && echo yes || echo no)"

FID1=$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 0' $REG/v.txt | grep -o '<oc:fileid>[0-9]*' | grep -o '[0-9]*')
curl -s -o /dev/null -u $AUTH -X MOVE -H "Destination: $REG/v-renamed.txt" $REG/v.txt
FID2=$(curl -s -u $AUTH -X PROPFIND -H 'Depth: 0' $REG/v-renamed.txt | grep -o '<oc:fileid>[0-9]*' | grep -o '[0-9]*')
check "regress: fileid stable across rename" "$FID1" "$FID2"
VLIST2=$(curl -s -u $AUTH -X PROPFIND -H "Depth: 1" "$BASE/remote.php/dav/versions/demo/versions/$FID2/")
check "regress: versions follow rename" yes "$([ "$(echo "$VLIST2" | grep -o "dav/versions/demo/versions/$FID2/[0-9][0-9]*" | wc -l)" -ge 1 ] && echo yes || echo no)"
VT2="/remote.php/$(echo "$VLIST2" | grep -o "dav/versions/demo/versions/$FID2/[0-9][0-9]*" | sort -u | head -1)"
check "regress: renamed version content readable" ver1 "$(curl -s -u $AUTH "$BASE$VT2" | tr -d '
')"
curl -s -o /dev/null -u $AUTH -X DELETE $REG/v-renamed.txt

curl -s -o /dev/null -u $AUTH -X DELETE $REG

# --- multi-user scenario (requires a second user bob; see README:
#     RUSTCLOUD_ADDUSER="bob:bobpass" rustcloud --adduser + server restart) ---
BOB="bob:bobpass"
if [ "$(code -u $BOB -X PROPFIND -H 'Depth: 0' "$BASE/remote.php/dav/files/bob/")" = "207" ]; then
  BOBDAV="$BASE/remote.php/dav/files/bob"
  check "multi: bob auth" 207 "$(code -u $BOB -X PROPFIND -H 'Depth: 0' $BOBDAV/)"
  check "multi: bob cannot list demo" 404 "$(code -u $BOB -X PROPFIND -H 'Depth: 0' $DAV/)"
  check "multi: bob cannot write to demo" 404 "$(printf x | curl -s -o /dev/null -w '%{http_code}' -u $BOB -T - $DAV/smoke/bob-intrusion.txt)"
  check "multi: demo cannot list bob" 404 "$(code -u $AUTH -X PROPFIND -H 'Depth: 0' $BOBDAV/)"

  # activity isolation: demo's events are invisible to bob and vice versa
  curl -s -o /dev/null -u $AUTH -T - $DAV/smoke/multi-evt-$$.txt <<< "demo event"
  sleep 1
  check "multi: bob activity no demo events" 0 "$(curl -s -u $BOB "$BASE/ocs/v2.php/apps/activity/api/v2/activity/all?format=json" | grep -c multi-evt-$$.txt)"
  check "multi: demo activity has own event" yes "$(curl -s -u $AUTH "$BASE/ocs/v2.php/apps/activity/api/v2/activity/all?format=json" | grep -q multi-evt-$$.txt && echo yes || echo no)"

  # user-share (shareType 0): creation and visibility in the initiator's list
  SHARE=$(MSYS_NO_PATHCONV=1 curl -s -u $AUTH -X POST -H 'OCS-APIRequest: true' \
    -d "path=/smoke/multi-evt-$$.txt&shareType=0&shareWith=bob&permissions=19" \
    "$BASE/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json")
  check "multi: user share created" yes "$(echo "$SHARE" | grep -q '"share_with":"bob"' && echo yes || echo no)"
  # duplicate name: sharing another file with the same basename mounts it as "name (2)"
  curl -s -o /dev/null -u $AUTH -T - $DAV/smoke/sub/multi-evt-$$.txt <<< "dup"
  SHARE2=$(MSYS_NO_PATHCONV=1 curl -s -u $AUTH -X POST -H 'OCS-APIRequest: true'     -d "path=/smoke/sub/multi-evt-$$.txt&shareType=0&shareWith=bob&permissions=19"     "$BASE/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json")
  check "multi: duplicate name uniquified" yes "$(echo "$SHARE2" | grep -q 'file_target.*multi-evt-.* (2)' && echo yes || echo no)"
  check "multi: recipient sees uniquified copy" "dup" "$(curl -s -u $BOB "$BASE/remote.php/dav/files/bob/multi-evt-$$.txt%20(2)")"
  curl -s -o /dev/null -u $BOB -X DELETE "$BASE/remote.php/dav/files/bob/multi-evt-$$.txt%20(2)"
  curl -s -o /dev/null -u $AUTH -X DELETE $DAV/smoke/sub/multi-evt-$$.txt
  check "multi: share in initiator list" yes "$(curl -s -u $AUTH "$BASE/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json" | grep -q multi-evt-$$.txt && echo yes || echo no)"

  # --- receiving the share as recipient ---
  check "multi: bob shared_with_me" yes "$(curl -s -u $BOB "$BASE/ocs/v2.php/apps/files_sharing/api/v1/shares?shared_with_me=true&format=json" | grep -q multi-evt-$$.txt && echo yes || echo no)"
  check "multi: bob lists shares at root" 207 "$(code -u $BOB -X PROPFIND -H 'Depth: 1' "$BASE/remote.php/dav/files/bob/")"
  check "multi: bob lists shared file" yes "$(curl -s -u $BOB -X PROPFIND -H 'Depth: 1' "$BASE/remote.php/dav/files/bob/" | grep -q multi-evt-$$.txt && echo yes || echo no)"
  check "multi: bob reads shared file" "demo event" "$(curl -s -u $BOB "$BASE/remote.php/dav/files/bob/multi-evt-$$.txt")"
  check "multi: bob writes via share" 204 "$(printf 'bob edit' | curl -s -o /dev/null -w '%{http_code}' -u $BOB -T - "$BASE/remote.php/dav/files/bob/multi-evt-$$.txt")"
  check "multi: bob edit visible to owner" "bob edit" "$(curl -s -u $AUTH $DAV/smoke/multi-evt-$$.txt)"
  check "multi: bob activity got share event" yes "$(curl -s -u $BOB "$BASE/ocs/v2.php/apps/activity/api/v2/activity/all?format=json" | grep -q multi-evt-$$.txt && echo yes || echo no)"

  # --- LOCK/UNLOCK ---
  LOCKRESP=$(curl -s -D - -o /dev/null -u $AUTH -X LOCK -H 'Timeout: Second-120' \
    --data '<?xml version="1.0"?><d:lockinfo xmlns:d="DAV:"><d:lockscope><d:exclusive/></d:lockscope></d:lockinfo>' \
    $DAV/smoke/multi-evt-$$.txt)
  LOCKTOK=$(echo "$LOCKRESP" | grep -io '<opaquelocktoken:[^>]*' | head -1 | tr -d '<')
  check "lock: LOCK 200" 200 "$(echo "$LOCKRESP" | head -1 | grep -o 200)"
  check "lock: token issued" yes "$([ -n "$LOCKTOK" ] && echo yes || echo no)"
  check "lock: other user write rejected" 423 "$(printf x | curl -s -o /dev/null -w '%{http_code}' -u $BOB -T - "$BASE/remote.php/dav/files/bob/multi-evt-$$.txt")"
  check "lock: owner write allowed" 204 "$(printf 'bob edit2' | curl -s -o /dev/null -w '%{http_code}' -u $AUTH -T - $DAV/smoke/multi-evt-$$.txt)"
  check "lock: other user with token allowed" 204 "$(printf 'bob edit3' | curl -s -o /dev/null -w '%{http_code}' -u $BOB -T - -H "If: (<$LOCKTOK>)" "$BASE/remote.php/dav/files/bob/multi-evt-$$.txt")"
  check "lock: UNLOCK" 204 "$(curl -s -o /dev/null -w '%{http_code}' -u $AUTH -X UNLOCK -H "Lock-Token: <$LOCKTOK>" $DAV/smoke/multi-evt-$$.txt)"
  check "lock: write after unlock" 204 "$(printf 'bob edit4' | curl -s -o /dev/null -w '%{http_code}' -u $BOB -T - "$BASE/remote.php/dav/files/bob/multi-evt-$$.txt")"
  check "lock: UNLOCK without lock" 409 "$(curl -s -o /dev/null -w '%{http_code}' -u $AUTH -X UNLOCK -H "Lock-Token: <$LOCKTOK>" $DAV/smoke/multi-evt-$$.txt)"

  curl -s -o /dev/null -u $AUTH -X DELETE $DAV/smoke/multi-evt-$$.txt
else
  echo "skip multi-user tests (no bob user; create it: RUSTCLOUD_ADDUSER=\"bob:bobpass\" rustcloud --adduser, then restart)"
fi

# --- cleanup
curl -s -o /dev/null -u $AUTH -X DELETE $DAV/smoke/

echo
echo "=== $PASS passed, $FAIL failed"
exit $([ $FAIL -eq 0 ] && echo 0 || echo 1)
