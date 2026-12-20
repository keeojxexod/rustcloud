#!/usr/bin/env python3
"""Concurrent large-file streaming tests for the isolated Rustcloud instance.

Example (does not touch ports 8080 or 8082):
    python tests/streaming_load_test.py --base-url http://127.0.0.1:8081 \
        --user demo --password 'Test-2026!' --size-mb 32 --concurrency 5

The script sends and receives files in 64 KiB chunks. It does not construct a
whole-file buffer in the test client. It covers full and ranged downloads,
concurrent uploads/downloads, chunked WebDAV assembly, and preservation of an
existing file when a client disconnects during PUT.
"""

import argparse
import base64
import hashlib
import http.client
import json
import sys
import tempfile
import threading
import time
import uuid
import zipfile
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import quote, urlsplit

BUFFER_SIZE = 64 * 1024


def header(headers, name):
    for key, value in headers.items():
        if key.lower() == name.lower():
            return value
    raise KeyError(name)


class LoadTest:
    def __init__(self, base_url, user, password):
        parsed = urlsplit(base_url)
        if parsed.scheme not in ("http", "https") or not parsed.hostname:
            raise ValueError("base URL must be an http(s) URL")
        self.scheme = parsed.scheme
        self.host = parsed.hostname
        self.port = parsed.port or (443 if parsed.scheme == "https" else 80)
        self.user = user
        token = base64.b64encode(f"{user}:{password}".encode()).decode()
        self.auth = f"Basic {token}"
        self.prefix = f"stream-load-{uuid.uuid4().hex}"
        self.created = []
        self._lock = threading.Lock()

    def connection(self):
        if self.scheme == "https":
            return http.client.HTTPSConnection(self.host, self.port, timeout=180)
        return http.client.HTTPConnection(self.host, self.port, timeout=180)

    @staticmethod
    def url_path(path):
        return quote(path, safe="/")

    def headers(self, extra=None):
        result = {"Authorization": self.auth}
        if extra:
            result.update(extra)
        return result

    def request(self, method, path, body=None, headers=None, expected=(200, 201, 204)):
        connection = self.connection()
        try:
            connection.request(
                method,
                self.url_path(path),
                body=body,
                headers=self.headers(headers),
            )
            response = connection.getresponse()
            data = response.read()
            if response.status not in expected:
                raise AssertionError(
                    f"{method} {path}: expected {expected}, got {response.status}: {data[:500]!r}"
                )
            return response.status, dict(response.getheaders()), data
        finally:
            connection.close()

    def remember(self, path):
        with self._lock:
            self.created.append(path)

    def put_stream(self, path, size, seed=0, remember=True):
        """PUT a deterministic file without allocating its complete contents."""
        connection = self.connection()
        digest = hashlib.sha256()
        try:
            connection.putrequest("PUT", self.url_path(path))
            for name, value in self.headers(
                {"Content-Length": str(size), "Content-Type": "application/octet-stream"}
            ).items():
                connection.putheader(name, value)
            connection.endheaders()
            remaining = size
            while remaining:
                amount = min(BUFFER_SIZE, remaining)
                data = bytes([seed & 0xFF]) * amount
                connection.send(data)
                digest.update(data)
                remaining -= amount
            response = connection.getresponse()
            response.read()
            if response.status not in (201, 204):
                raise AssertionError(f"PUT {path}: got HTTP {response.status}")
            if remember:
                self.remember(path)
            return response.status, digest.hexdigest()
        finally:
            connection.close()

    def get_hash(self, path, expected_status=200, range_header=None):
        connection = self.connection()
        digest = hashlib.sha256()
        received = 0
        try:
            headers = self.headers()
            if range_header:
                headers["Range"] = range_header
            connection.request("GET", self.url_path(path), headers=headers)
            response = connection.getresponse()
            if response.status != expected_status:
                data = response.read(500)
                raise AssertionError(
                    f"GET {path}: expected HTTP {expected_status}, got {response.status}: {data!r}"
                )
            while True:
                data = response.read(BUFFER_SIZE)
                if not data:
                    break
                digest.update(data)
                received += len(data)
            return response.status, dict(response.getheaders()), received, digest.hexdigest()
        finally:
            connection.close()

    def zip_download(self, paths):
        """Download and validate a ZIP through a temporary client-side file."""
        connection = self.connection()
        try:
            body = json.dumps({"paths": paths}).encode()
            connection.request(
                "POST",
                "/api/download/zip",
                body=body,
                headers=self.headers({"Content-Type": "application/json"}),
            )
            response = connection.getresponse()
            if response.status != 200:
                data = response.read(500)
                raise AssertionError(f"ZIP download: HTTP {response.status}: {data!r}")
            with tempfile.TemporaryFile() as temporary:
                while True:
                    data = response.read(BUFFER_SIZE)
                    if not data:
                        break
                    temporary.write(data)
                temporary.seek(0)
                entries = []
                with zipfile.ZipFile(temporary) as archive:
                    for info in archive.infolist():
                        digest = hashlib.sha256()
                        size = 0
                        with archive.open(info) as entry:
                            while True:
                                data = entry.read(BUFFER_SIZE)
                                if not data:
                                    break
                                digest.update(data)
                                size += len(data)
                        entries.append((info.filename, size, digest.hexdigest()))
                return entries
        finally:
            connection.close()

    def delete(self, path, expected=(204, 404)):
        return self.request("DELETE", path, expected=expected)

    def cleanup(self):
        for path in reversed(self.created):
            try:
                self.delete(path)
            except Exception as error:
                print(f"cleanup warning for {path}: {error}", file=sys.stderr)


def hash_repeated(size, seed):
    digest = hashlib.sha256()
    remaining = size
    data = bytes([seed & 0xFF]) * min(BUFFER_SIZE, max(size, 1))
    while remaining:
        amount = min(len(data), remaining)
        digest.update(data[:amount])
        remaining -= amount
    return digest.hexdigest()


def run_load_test(args):
    client = LoadTest(args.base_url, args.user, args.password)
    size = args.size_mb * 1024 * 1024
    if size <= 0:
        raise ValueError("--size-mb must be positive")
    root = f"/remote.php/dav/files/{client.user}/{client.prefix}"
    client.remember(root)
    started = time.monotonic()
    try:
        print(f"Uploading {size / 1024 / 1024:.1f} MiB test file")
        _, expected_hash = client.put_stream(f"{root}/source.bin", size, seed=7)

        print(f"Running {args.concurrency} concurrent full downloads")
        with ThreadPoolExecutor(max_workers=args.concurrency) as pool:
            results = list(
                pool.map(
                    lambda _: client.get_hash(f"{root}/source.bin"),
                    range(args.concurrency),
                )
            )
        for status, headers, received, digest in results:
            assert received == size, (received, size)
            assert digest == expected_hash
            assert int(header(headers, "Content-Length")) == size

        range_start = min(123, size - 1)
        range_length = min(4096, size - range_start)
        range_end = range_start + range_length - 1
        status, headers, received, digest = client.get_hash(
            f"{root}/source.bin",
            expected_status=206,
            range_header=f"bytes={range_start}-{range_end}",
        )
        assert received == range_length
        assert digest == hash_repeated(range_length, 7)
        assert header(headers, "Content-Range") == f"bytes {range_start}-{range_end}/{size}"
        print("Range download passed")

        print("Testing streaming ZIP download")
        entries = client.zip_download([f"{client.prefix}/source.bin"])
        assert entries == [("source.bin", size, expected_hash)], entries
        print("ZIP download passed")

        print(f"Running {args.concurrency} concurrent uploads")
        upload_paths = [f"{root}/upload-{index}.bin" for index in range(args.concurrency)]
        with ThreadPoolExecutor(max_workers=args.concurrency) as pool:
            list(pool.map(lambda path: client.put_stream(path, size, seed=11), upload_paths))
        for path in upload_paths:
            _, _, received, digest = client.get_hash(path)
            assert received == size
            assert digest == hash_repeated(size, 11)
        print("Concurrent uploads passed")

        print("Testing chunked WebDAV assembly")
        upload_id = f"{client.prefix}-chunks"
        upload_root = f"/remote.php/dav/uploads/{client.user}/{upload_id}"
        client.request("MKCOL", upload_root)
        client.remember(upload_root)
        first_size = size // 2
        second_size = size - first_size
        client.put_stream(f"{upload_root}/00000001", first_size, seed=21, remember=False)
        client.put_stream(f"{upload_root}/00000002", second_size, seed=22, remember=False)
        destination = f"{root}/assembled.bin"
        client.request(
            "MOVE",
            f"{upload_root}/.file",
            headers={"Destination": destination},
        )
        client.remember(destination)
        _, _, received, digest = client.get_hash(destination)
        # Hash the two parts without creating a whole-file buffer.
        expected = hashlib.sha256()
        for part_size, seed in ((first_size, 21), (second_size, 22)):
            remaining = part_size
            block = bytes([seed]) * min(BUFFER_SIZE, max(part_size, 1))
            while remaining:
                amount = min(len(block), remaining)
                expected.update(block[:amount])
                remaining -= amount
        assert received == size
        assert digest == expected.hexdigest()
        print("Chunk assembly passed")

        if not args.skip_failed_upload:
            print("Testing failed PUT preserves the previous file")
            preserve_path = f"{root}/preserve.bin"
            old_data = b"old-content"
            client.request("PUT", preserve_path, body=old_data)
            client.remember(preserve_path)
            connection = client.connection()
            try:
                connection.putrequest("PUT", client.url_path(preserve_path))
                for name, value in client.headers(
                    {"Content-Length": str(len(old_data) + BUFFER_SIZE)}
                ).items():
                    connection.putheader(name, value)
                connection.endheaders()
                connection.send(b"x" * BUFFER_SIZE)
            finally:
                # Closing before the declared Content-Length is sent simulates a
                # broken upload; the server must retain the old destination.
                connection.close()
            time.sleep(0.5)
            _, _, received, digest = client.get_hash(preserve_path)
            assert received == len(old_data)
            assert digest == hashlib.sha256(old_data).hexdigest()
            print("Failed-upload preservation passed")
    finally:
        client.cleanup()
    print(f"STREAMING LOAD TEST PASSED in {time.monotonic() - started:.1f}s")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base-url", default="http://127.0.0.1:8081")
    parser.add_argument("--user", default="demo")
    parser.add_argument("--password", default="Test-2026!")
    parser.add_argument("--size-mb", type=int, default=32)
    parser.add_argument("--concurrency", type=int, default=5)
    parser.add_argument("--skip-failed-upload", action="store_true")
    args = parser.parse_args()
    if args.concurrency < 1:
        parser.error("--concurrency must be at least 1")
    run_load_test(args)


if __name__ == "__main__":
    main()
