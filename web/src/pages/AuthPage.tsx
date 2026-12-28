import { Fingerprint, KeyRound, Terminal } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { PasswordStrengthInput } from "@/components/ui/origin-inputs";
import { Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { api, getBasePath, setCsrfToken, type AdminView } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_TACTILE, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";

function InteractivePixelGrid() {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const cellSize = 32;
    const radius = 116;

    let width = 0;
    let height = 0;
    let cols = 0;
    let rows = 0;
    let heats = new Float32Array(0);
    let pointerX = -9999;
    let pointerY = -9999;
    let rafId = 0;

    interface PulseWave {
      x: number;
      y: number;
      startAt: number;
      speed: number;
      bandWidth: number;
      strength: number;
      maxRadius: number;
    }

    const pulses: PulseWave[] = [];

    const resize = () => {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      width = window.innerWidth;
      height = window.innerHeight;
      canvas.width = Math.floor(width * dpr);
      canvas.height = Math.floor(height * dpr);
      canvas.style.width = `${width}px`;
      canvas.style.height = `${height}px`;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      cols = Math.ceil(width / cellSize) + 1;
      rows = Math.ceil(height / cellSize) + 1;
      heats = new Float32Array(cols * rows);
    };

    const drawStaticGrid = () => {
      ctx.fillStyle = "#1D1D1D";
      ctx.fillRect(0, 0, width, height);
      ctx.strokeStyle = "rgba(110, 110, 110, 0.14)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (let x = 0; x <= width; x += cellSize) {
        ctx.moveTo(x + 0.5, 0);
        ctx.lineTo(x + 0.5, height);
      }
      for (let y = 0; y <= height; y += cellSize) {
        ctx.moveTo(0, y + 0.5);
        ctx.lineTo(width, y + 0.5);
      }
      ctx.stroke();
    };

    const render = (now: number) => {
      drawStaticGrid();

      if (!reducedMotion) {
        for (let i = pulses.length - 1; i >= 0; i--) {
          const p = pulses[i];
          const elapsed = (now - p.startAt) / 1000;
          if (elapsed < 0) continue;
          const waveR = elapsed * p.speed;
          if (waveR - p.bandWidth > p.maxRadius) {
            pulses.splice(i, 1);
          }
        }

        for (let r = 0; r < rows; r++) {
          const cy = r * cellSize + cellSize * 0.5;
          for (let c = 0; c < cols; c++) {
            const idx = r * cols + c;
            const cx = c * cellSize + cellSize * 0.5;
            const dx = cx - pointerX;
            const dy = cy - pointerY;
            const dist = Math.hypot(dx, dy);
            let target = dist < radius ? Math.pow(1 - dist / radius, 1.55) : 0;

            for (let i = 0; i < pulses.length; i++) {
              const p = pulses[i];
              const elapsed = (now - p.startAt) / 1000;
              if (elapsed < 0) continue;
              const progress = Math.min(1, (elapsed * p.speed) / p.maxRadius);
              const easedRadius = p.maxRadius * (1 - Math.pow(1 - progress, 1.65));
              const pDist = Math.hypot(cx - p.x, cy - p.y);
              const delta = Math.abs(pDist - easedRadius);
              if (delta < p.bandWidth) {
                const ring = Math.exp(-Math.pow(delta / (p.bandWidth * 0.45), 2));
                const fade = Math.pow(1 - progress, 0.75);
                const waveHit = ring * fade * p.strength;
                if (waveHit > target) {
                  target = waveHit;
                }
              }
            }

            const prev = heats[idx];
            const rate = target > prev ? 0.3 : 0.085;
            const next = prev + (target - prev) * rate;
            heats[idx] = next < 0.004 ? 0 : next;

            if (heats[idx] > 0.004) {
              const h = Math.min(1, heats[idx]);
              const size = cellSize * (0.58 + 0.52 * h);
              const x = cx - size * 0.5;
              const y = cy - size * 0.5;
              const rCorner = 3 + h * 3;

              ctx.fillStyle = `rgba(240, 135, 0, ${(h * 0.92).toFixed(3)})`;
              ctx.beginPath();
              ctx.roundRect(x, y, size, size, rCorner);
              ctx.fill();
            }
          }
        }
      }

      rafId = window.requestAnimationFrame(render);
    };

    const onPointerMove = (e: PointerEvent) => {
      pointerX = e.clientX;
      pointerY = e.clientY;
    };

    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as HTMLElement | null;
      if (target?.closest("[data-auth-card]")) return;
      const now = performance.now();
      const maxR = Math.hypot(
        Math.max(e.clientX, width - e.clientX),
        Math.max(e.clientY, height - e.clientY),
      ) + 120;

      pulses.push(
        {
          x: e.clientX,
          y: e.clientY,
          startAt: now,
          speed: 780,
          bandWidth: 115,
          strength: 1.0,
          maxRadius: maxR,
        },
        {
          x: e.clientX,
          y: e.clientY,
          startAt: now + 150,
          speed: 680,
          bandWidth: 92,
          strength: 0.72,
          maxRadius: maxR * 0.85,
        },
      );
      if (pulses.length > 14) {
        pulses.splice(0, pulses.length - 14);
      }
    };

    const onPointerLeave = () => {
      pointerX = -9999;
      pointerY = -9999;
    };

    resize();
    if (reducedMotion) {
      drawStaticGrid();
    } else {
      rafId = window.requestAnimationFrame(render);
      window.addEventListener("pointermove", onPointerMove, { passive: true });
      window.addEventListener("pointerdown", onPointerDown, { passive: true });
      window.addEventListener("pointerleave", onPointerLeave);
      window.addEventListener("blur", onPointerLeave);
    }
    window.addEventListener("resize", resize);

    return () => {
      window.cancelAnimationFrame(rafId);
      window.removeEventListener("resize", resize);
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerleave", onPointerLeave);
      window.removeEventListener("blur", onPointerLeave);
    };
  }, []);

  return (
    <canvas
      ref={canvasRef}
      aria-hidden="true"
      className="fixed inset-0 z-0 pointer-events-none"
    />
  );
}

export function AuthPage({
  initialized,
  onAuthenticated,
}: {
  initialized: boolean;
  version: string;
  onAuthenticated: (admin: AdminView) => void;
}) {
  const { t, locale } = useI18n();
  const docsUrl = "https://github.com/Zurvan-Core/Didvan/tree/master/docs";
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [totpCode, setTotpCode] = useState("");
  const [needsTotp, setNeedsTotp] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [shakeKey, setShakeKey] = useState(0);

  const onSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSubmitting(true);
    try {
      const res = initialized
        ? await api.login(username, password, totpCode)
        : await api.setup(username, password);
      setCsrfToken(res.csrf_token);
      toast.success(initialized ? t("Signed in to Didvan") : t("SuperAdmin created"));
      onAuthenticated(res.admin);
    } catch (err) {
      const msg = err instanceof Error ? err.message : t("Authentication failed");
      if (msg.includes("totp_required")) {
        setNeedsTotp(true);
        setErrorMsg("Two-factor code required. Enter the 6-digit code from your authenticator.");
      } else {
        setErrorMsg(msg);
        setShakeKey((k) => k + 1);
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="relative min-h-[100dvh] bg-[#1D1D1D] overflow-hidden flex items-center justify-center p-6">
      <InteractivePixelGrid />

      <motion.div
        data-auth-card="true"
        initial={{ opacity: 0, y: -8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.28, ease: EASE_OUT }}
        className="fixed top-6 inset-x-7 z-20 flex items-center justify-between gap-3 select-none"
      >
        <a
          href={docsUrl}
          target="_blank"
          rel="noopener noreferrer"
          className="flex items-center gap-3 text-[#FDFDFD] hover:opacity-90 transition-opacity duration-150"
        >
          <img
            src={`${getBasePath()}/logo.png`}
            alt={locale === "fa" ? "دیدوان" : "Didvan"}
            className="h-9 w-9 object-contain"
          />
          <span className="text-base font-semibold tracking-tight text-[#FDFDFD]">
            {locale === "fa" ? "دیدوان · Didvan" : "Didvan"}
          </span>
        </a>
        <div className="flex items-center gap-2 text-xs">
          <a
            href={docsUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="rounded-lg bg-[#242424] hover:bg-[#2C2C2C] px-3 py-1.5 font-medium text-[#FDFDFD]/85 hover:text-[#FDFDFD] transition-[background-color,color] duration-150"
          >
            {t("shell.docs")}
          </a>
          <a
            href="https://github.com/Zurvan-Core/Didvan"
            target="_blank"
            rel="noopener noreferrer"
            className="hidden sm:inline-flex rounded-lg bg-[#242424] hover:bg-[#2C2C2C] px-3 py-1.5 font-mono text-[#FDFDFD]/80 hover:text-[#FDFDFD] transition-[background-color,color] duration-150"
          >
            GitHub
          </a>
        </div>
      </motion.div>

      <motion.div
        data-auth-card="true"
        key={shakeKey}
        initial={shakeKey > 0 ? { x: -8 } : { opacity: 0, y: 18, scale: 0.96 }}
        animate={
          shakeKey > 0
            ? { x: [0, -8, 8, -5, 5, 0] }
            : { opacity: 1, y: 0, scale: 1 }
        }
        transition={{ duration: shakeKey > 0 ? 0.3 : 0.34, ease: EASE_OUT }}
        className="relative z-10 w-full max-w-[536px]"
      >
        <Card className="p-8 sm:p-10 space-y-6 shadow-2xl shadow-black/45">
          <motion.div
            variants={STAGGER_CONTAINER}
            initial="hidden"
            animate="show"
            className="space-y-6"
          >
            <motion.div variants={STAGGER_ITEM} className="flex items-center gap-3.5">
              <KeyRound className="h-6 w-6 text-[#FDFDFD] shrink-0" strokeWidth={1.75} />
              <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
                {initialized ? t("auth.login_title") : t("auth.setup_title")}
              </h1>
            </motion.div>

            <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

            <form onSubmit={onSubmit} className="space-y-5">
              <motion.div variants={STAGGER_ITEM} className="space-y-2">
                <label className="text-xs font-medium text-[#FDFDFD]/80">
                  {t("auth.username")}
                </label>
                <Input
                  required
                  autoFocus
                  value={username}
                  onChange={(e) => setUsername(e.target.value)}
                  placeholder="operator"
                  className="h-11 text-sm"
                />
              </motion.div>

              <motion.div variants={STAGGER_ITEM} className="space-y-2">
                <label className="text-xs font-medium text-[#FDFDFD]/80">
                  {t("auth.password")}
                </label>
                <PasswordStrengthInput
                  value={password}
                  onChange={setPassword}
                  placeholder={t("Enter password")}
                  showStrength={!initialized}
                />
              </motion.div>

              <AnimatePresence initial={false}>
                {initialized && needsTotp && (
                  <motion.div
                    initial={{ opacity: 0, height: 0, y: -6 }}
                    animate={{ opacity: 1, height: "auto", y: 0 }}
                    exit={{ opacity: 0, height: 0, y: -6 }}
                    transition={{ duration: 0.2, ease: EASE_OUT }}
                    className="overflow-hidden"
                  >
                    <div className="space-y-2 pt-1">
                      <label className="text-xs font-medium text-[#FDFDFD]/80">
                        {t("auth.totp")}
                      </label>
                      <Input
                        autoFocus
                        value={totpCode}
                        onChange={(e) => setTotpCode(e.target.value)}
                        placeholder={t("123456 or XXXX-XXXX")}
                        className="h-11 font-mono text-sm tracking-widest"
                      />
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>

              <motion.div variants={STAGGER_ITEM} whileTap={{ scale: 0.98 }} transition={SPRING_TACTILE}>
                <Button type="submit" size="lg" className="w-full h-12 text-sm" disabled={submitting}>
                  <Terminal className="h-4 w-4" strokeWidth={1.75} />
                  {submitting
                    ? "Verifying..."
                    : initialized
                      ? t("auth.submit_login")
                      : t("auth.submit_setup")}
                </Button>
              </motion.div>

              {initialized && typeof window !== "undefined" && Boolean(window.PublicKeyCredential) && (
                <motion.div variants={STAGGER_ITEM} whileTap={{ scale: 0.98 }} transition={SPRING_TACTILE}>
                  <Button
                    type="button"
                    variant="secondary"
                    size="lg"
                    className="w-full h-11 text-sm"
                    disabled={submitting}
                    onClick={async () => {
                      setErrorMsg(null);
                      setSubmitting(true);
                      try {
                        const fromB64 = (raw: string): Uint8Array => {
                          const b64 = raw.replace(/-/g, "+").replace(/_/g, "/");
                          const padded = b64 + "=".repeat((4 - (b64.length % 4)) % 4);
                          const bin = atob(padded);
                          const out = new Uint8Array(bin.length);
                          for (let i = 0; i < bin.length; i += 1) out[i] = bin.charCodeAt(i);
                          return out;
                        };
                        const toB64 = (buf: ArrayBuffer): string => {
                          const bytes = new Uint8Array(buf);
                          let bin = "";
                          for (let i = 0; i < bytes.length; i += 1) bin += String.fromCharCode(bytes[i]);
                          return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
                        };
                        const start = await api.passkeyLoginStart(username.trim() || undefined);
                        const assertion = (await navigator.credentials.get({
                          publicKey: {
                            challenge: fromB64(start.challenge) as BufferSource,
                            rpId: window.location.hostname,
                            allowCredentials: start.allow_credentials.map((id) => ({
                              type: "public-key",
                              id: fromB64(id) as BufferSource,
                            })),
                            userVerification: "preferred",
                            timeout: 60_000,
                          },
                        })) as PublicKeyCredential | null;
                        if (!assertion) {
                          setErrorMsg("Passkey authentication cancelled");
                          return;
                        }
                        const resp = assertion.response as AuthenticatorAssertionResponse;
                        const res = await api.passkeyLoginFinish({
                          credential_id: assertion.id,
                          client_data_json_b64: toB64(resp.clientDataJSON),
                          authenticator_data_b64: toB64(resp.authenticatorData),
                          signature_b64: toB64(resp.signature),
                        });
                        setCsrfToken(res.csrf_token);
                        onAuthenticated(res.admin);
                      } catch (err) {
                        setErrorMsg(err instanceof Error ? err.message : "Passkey login failed");
                      } finally {
                        setSubmitting(false);
                      }
                    }}
                  >
                    <Fingerprint className="h-4 w-4" strokeWidth={1.75} />{t("Sign In With Passkey")}</Button>
                </motion.div>
              )}
            </form>
          </motion.div>
        </Card>
      </motion.div>
    </div>
  );
}
