import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KOD_BIN = os.path.join(ROOT, "target", "release", "kod")
TEST_JS = os.path.join(ROOT, "examples", "https_tls_test.js")


def main():
    with tempfile.TemporaryDirectory() as tmpdir:
        cert_path = os.path.join(tmpdir, "cert.pem")
        key_path = os.path.join(tmpdir, "key.pem")

        subprocess.run(
            [
                "openssl",
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-keyout",
                key_path,
                "-out",
                cert_path,
                "-days",
                "1",
                "-nodes",
                "-subj",
                "/CN=127.0.0.1",
                "-addext",
                "subjectAltName=IP:127.0.0.1",
            ],
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )

        env = os.environ.copy()
        env["KOD_TEST_CERT"] = cert_path
        env["KOD_TEST_KEY"] = key_path
        env["KOD_HTTPS_PORT"] = "18443"
        env["KOD_TLS_PORT"] = "18444"

        res = subprocess.run(
            [KOD_BIN, TEST_JS],
            cwd=ROOT,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            timeout=20,
        )
        print(res.stdout, end="")
        if res.stderr:
            print(res.stderr, file=sys.stderr, end="")

        if res.returncode != 0:
            sys.exit(res.returncode)
        assert "ALL_HTTPS_TLS_TESTS_PASSED" in res.stdout, "Missing pass marker"
        print("Python wrapper verified: ALL_HTTPS_TLS_TESTS_PASSED")


if __name__ == "__main__":
    main()
