#!/usr/bin/env bash
# Smoke-тесты fake Nextcloud server. Запуск: ./tests/smoke.sh [BASE_URL]
# Требуется запущенный сервер (cargo run) и curl. Пользователь demo/demo.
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

# --- базовые эндпоинты
check "status.php" 200 "$(code $BASE/status.php)"
check "capabilities" 200 "$(code -u $AUTH $BASE/ocs/v1.php/cloud/capabilities)"
check "ocs user v2" 200 "$(code -u $AUTH $BASE/ocs/v2.php/cloud/user)"
check "notifications 200" 200 "$(code -u $AUTH $BASE/ocs/v2.php/apps/notifications/api/v2/notifications)"
check "heartbeat 204" 204 "$(code $BASE/index.php/204)"
check "avatar 200 png" "200 image/png" "$(curl -s -o /dev/null -w '%{http_code} %{content_type}' -u $AUTH $BASE/remote.php/dav/avatars/demo/128.png)"

# --- авторизация
check "unauthorized propfind" 401 "$(code -X PROPFIND $DAV/)"
check "bad password" 401 "$(code -u demo:WRONG -X PROPFIND $DAV/)"

# --- webdav алиас /remote.php/webdav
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

# --- Range (докачка)
FULL=$(curl -s -u $AUTH $DAV/smoke/range.bin)
check "range a-b" "line2" "$(curl -s -u $AUTH -H 'Range: bytes=6-11' $DAV/smoke/range.bin)"
check "range a-" "$(printf 'line2\nline3\n')" "$(curl -s -u $AUTH -H 'Range: bytes=6-' $DAV/smoke/range.bin)"
check "range suffix -N" "$(printf 'line3\n')" "$(curl -s -u $AUTH -H 'Range: bytes=-6' $DAV/smoke/range.bin)"
check "range 206 + content-range" "206 bytes 6-11/18" \
  "$(curl -s -o /dev/null -w '%{http_code}' -u $AUTH -H 'Range: bytes=6-11' $DAV/smoke/range.bin) $(curl -s -D - -o /dev/null -u $AUTH -H 'Range: bytes=6-11' $DAV/smoke/range.bin | grep -i '^content-range' | cut -d' ' -f2- | tr -d '
')"
check "accept-ranges" bytes "$(curl -s -D - -o /dev/null -u $AUTH $DAV/smoke/range.bin | grep -i accept-ranges | awk '{print $2}' | tr -d '\r')"
check "range invalid ignored -> 200" 200 "$(code -u $AUTH -H 'Range: bytes=999-' $DAV/smoke/range.bin)"

# --- ETag меняется при записи
E1=$(curl -s -u $AUTH -X PROPFIND $DAV/smoke/range.bin | grep -o '<d:getetag>[^<]*' | cut -d'>' -f2)
printf 'changed content\n' | curl -s -o /dev/null -u $AUTH -T - $DAV/smoke/range.bin
E2=$(curl -s -u $AUTH -X PROPFIND $DAV/smoke/range.bin | grep -o '<d:getetag>[^<]*' | cut -d'>' -f2)
check "etag changes on write" changed "$([ "$E1" != "$E2" ] && echo changed || echo same)"

# --- If-Match (конфликты)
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

# --- квота
Q=$(curl -s -u $AUTH "$BASE/ocs/v2.php/cloud/user?format=json" | grep -o '"used":[0-9]*' | cut -d: -f2)
check "quota used > 0" yes "$([ "${Q:-0}" -gt 0 ] 2>/dev/null && echo yes || echo no)"
QU=$(curl -s -u $AUTH -X PROPFIND $DAV/smoke | grep -o '<d:quota-used-bytes>[0-9]*' | grep -o '[0-9]*')
check "propfind quota used > 0" yes "$([ "${QU:-0}" -gt 0 ] 2>/dev/null && echo yes || echo no)"

# --- path traversal
check "traversal blocked" 400 "$(code -u $AUTH --path-as-is "$DAV/../../server.log")"

# --- notify_push websocket (python-тест с изменением файла)
if command -v python >/dev/null; then
  if python tests/ws_test.py ${BASE#http://} >/dev/null 2>&1; then
    PASS=$((PASS+1)); echo "ok   notify_push websocket"
  else
    FAIL=$((FAIL+1)); echo "FAIL notify_push websocket"
  fi
fi

# --- поиск
mkdir -p data/demo && echo x > data/demo/smokefile-xyz.txt
R=$(curl -s -u $AUTH "$BASE/ocs/v2.php/search/providers/files/search?term=smokefile-xyz&format=json" | grep -c smokefile-xyz)
check "search finds file" 1 "$R"
R=$(curl -s -u $AUTH "$BASE/ocs/v2.php/search/providers?format=json" | grep -c '"id":"files"')
check "search providers" 1 "$R"
rm -f data/demo/smokefile-xyz.txt

# --- навигация
R=$(curl -s -u $AUTH "$BASE/ocs/v2.php/core/navigation/apps?format=json" | grep -c '"id":"files"')
check "navigation apps files" 1 "$R"

# --- XML PROPFIND валиден (регрессия: потерянный закрывающий тег ломал всех клиентов)
curl -s -u $AUTH -X PROPFIND $DAV/ -H "Depth: 1" --data \
  '<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:getlastmodified/></d:prop></d:propfind>' \
  | python -c "import sys,xml.dom.minidom; xml.dom.minidom.parseString(sys.stdin.buffer.read())" 2>/dev/null
check "propfind xml well-formed" 0 $?

# --- уборка
curl -s -o /dev/null -u $AUTH -X DELETE $DAV/smoke/

echo
echo "=== $PASS passed, $FAIL failed"
exit $([ $FAIL -eq 0 ] && echo 0 || echo 1)
