export function tunnelInstaller(panel: string, digest?: string | null) {
  const url = panel.replaceAll("'", "%27");
  const hosted = url.startsWith("https://") && !!digest && /^[a-f0-9]{64}$/.test(digest);
  function command(args: string) {
    if (!hosted) return ("sudo bash ./tht-install.sh " + args).trimEnd();
    return [
      "(set -eu",
      'kit=$(mktemp)',
      "trap 'unlink -- \"$kit\"' EXIT",
      "curl --proto '=https' -fsS -o \"$kit\" '" + url + "/tht-install.sh'",
      "printf '%s  %s\\n' '" + digest + "' \"$kit\" | sha256sum --strict --quiet -c -",
      ('sudo bash "$kit" ' + args).trimEnd() + ")",
    ].join("; ");
  }
  return {
    hosted,
    standalone: command(""),
    enroll: command("--managed-updates panel --url '" + url + "'"),
    stage: command("--stage"),
  };
}
