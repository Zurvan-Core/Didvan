using Workerd = import "/workerd/workerd.capnp";
const config :Workerd.Config = (
  services = [
    (name = "ingress", worker = (
      modules = [(name = "ingress.mjs", esModule = embed "ingress.mjs")],
      compatibilityDate = "2026-12-17",
      globalOutbound = "core",
      bindings = [
        (name = "ORIGIN_TOKEN", text = embed "origin.token"),
        (name = "ENABLED", text = "true"),
        (name = "PUBLIC_HOST", text = "edge.example.invalid"),
        (name = "ORIGIN_HOST", text = "origin.example.invalid"),
        (name = "WS_PATH", text = "/service")
      ]
    )),
    (name = "core", external = (
      address = "127.0.0.1:443",
      https = (certificateHost = "origin.example.invalid",
        tlsOptions = (trustedCertificates = [embed "ca.pem"]))
    ))
  ],
  sockets = [(name = "entry", address = "127.0.0.2:443",
    https = (tlsOptions = (keypair = (privateKey = embed "edge.key", certificateChain = embed "edge.pem"))),
    service = "ingress")]
);
