"""Disposable loopback servers for the ignored Rust file transfer tests."""

import asyncio
import logging
import shlex
import subprocess
import tempfile
import threading
from pathlib import Path

import asyncssh
from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import FTPHandler, TLS_FTPHandler
from pyftpdlib.servers import FTPServer

HOST = "127.0.0.1"
USER = "tester"
PASSWORD = "fixture-only"


class ImplicitTLS(TLS_FTPHandler):
    # Exercise the legacy LIST fallback on one of the four listeners.
    def ftp_MLST(self, path):
        self.respond("502 MLST unavailable")

    def ftp_MLSD(self, path):
        self.respond("502 MLSD unavailable")

    def handle(self):
        self.secure_connection(self.ssl_context)

    def handle_ssl_established(self):
        super().handle()


async def serve(base):
    cert = base / "cert.pem"
    key = base / "key.pem"
    subprocess.run(
        [
            "openssl", "req", "-x509", "-newkey", "ec",
            "-pkeyopt", "ec_paramgen_curve:prime256v1", "-noenc",
            "-keyout", key, "-out", cert, "-days", "1",
            "-subj", "/CN=localhost", "-addext", f"subjectAltName=IP:{HOST}",
            "-addext", "basicConstraints=critical,CA:FALSE",
        ],
        check=True,
    )
    TLS_FTPHandler.certfile = str(cert)
    TLS_FTPHandler.keyfile = str(key)
    TLS_FTPHandler.tls_control_required = True
    TLS_FTPHandler.tls_data_required = True
    servers = []
    for name, handler in [
        ("ftp", FTPHandler), ("ftps", TLS_FTPHandler), ("implicit", ImplicitTLS)
    ]:
        root = base / name
        root.mkdir()
        handler.authorizer = DummyAuthorizer()
        handler.authorizer.add_user(USER, PASSWORD, str(root), perm="elradfmwMT")
        server = FTPServer((HOST, 0), handler)
        (base / f"{name}.port").write_text(str(server.socket.getsockname()[1]))
        servers.append(server)
    # All three listeners share the default pyftpdlib event loop.
    threading.Thread(target=servers[0].serve_forever, daemon=True).start()

    host_key = asyncssh.generate_private_key("ssh-ed25519")
    client_key = asyncssh.generate_private_key("ssh-ed25519")
    client_key.write_private_key(base / "id_ed25519", passphrase=PASSWORD)
    (base / "fingerprint").write_text(host_key.get_fingerprint())
    root = base / "sftp"
    root.mkdir()

    class TestSSH(asyncssh.SSHServer):
        def password_auth_supported(self):
            return True

        def validate_password(self, username, password):
            return (username, password) == (USER, PASSWORD)

        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, key):
            return username == USER and key == client_key.convert_to_public()

    async with await asyncssh.create_server(
        TestSSH, HOST, 0, server_host_keys=[host_key],
        sftp_factory=lambda chan: asyncssh.SFTPServer(chan, chroot=str(root)),
    ) as ssh:
        (base / "sftp.port").write_text(str(ssh.get_port()))
        print(f"OBJECTWATCH_FILE_FIXTURE={shlex.quote(str(base))} "
              f"SSL_CERT_FILE={shlex.quote(str(cert))} "
              "cargo test --locked storage::files:: -- --include-ignored --skip bridge_s3_multipart", flush=True)
        await ssh.wait_closed()


if __name__ == "__main__":
    logging.basicConfig(level=logging.WARNING)
    with tempfile.TemporaryDirectory(prefix="objectwatch-fixture-") as directory:
        try:
            asyncio.run(serve(Path(directory)))
        except KeyboardInterrupt:
            pass
