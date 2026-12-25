import base64
import gzip
import json
import sys

setup = {"repos": sys.argv[1:2], "extensions": sys.argv[2:]}
code = base64.urlsafe_b64encode(gzip.compress(json.dumps(setup).encode())).decode().rstrip("=")
print(f"komado://setup/{code}")
