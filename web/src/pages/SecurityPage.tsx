import {OperatorAccess} from "@/components/management";
import { useI18n } from "@/lib/i18n";
import { useAutoAnimate } from "@formkit/auto-animate/react";
import { useQuery } from "@tanstack/react-query";
import { Fingerprint, ShieldAlert, ShieldCheck, Trash2, UserPlus } from "lucide-react";
import { motion } from "motion/react";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Drawer } from "vaul";
import { CopyableField, PasswordStrengthInput } from "@/components/ui/origin-inputs";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { api, type AdminRole, type AdminView, type TotpEnrollResponse } from "@/lib/api";
import { STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";

export function SecurityPage({
  currentAdmin,
  onAdminUpdated,
}: {
  currentAdmin: AdminView;
  onAdminUpdated: () => void;
}) {
  const { t, locale } = useI18n();
  const fa = locale === "fa";
  const { data: admins, refetch: refetchAdmins } = useQuery({
    queryKey: ["admins"],
    queryFn: api.listAdmins,
  });
  const { data: auditLogs, refetch: refetchAudit } = useQuery({
    queryKey: ["audit-logs"],
    queryFn: () => api.auditLogs(40),
  });
  const { data: passkeys, refetch: refetchPasskeys } = useQuery({
    queryKey: ["passkeys"],
    queryFn: api.listPasskeys,
  });

  const [newUser, setNewUser] = useState("");
  const [newPass, setNewPass] = useState("");
  const [newRole, setNewRole] = useState<AdminRole>("admin");
  const [formError, setFormError] = useState<string | null>(null);
  const [passkeyLabel, setPasskeyLabel] = useState("Hardware Security Key");
  const [registeringPasskey, setRegisteringPasskey] = useState(false);

  const [totpDrawerOpen, setTotpDrawerOpen] = useState(false);
  const [totpEnrollment, setTotpEnrollment] = useState<TotpEnrollResponse | null>(null);
  const [verifyCode, setVerifyCode] = useState("");
  const [adminRowsRef] = useAutoAnimate();

  const handleCreateAdmin = async (e: FormEvent) => {
    e.preventDefault();
    setFormError(null);
    try {
      await api.createAdmin(newUser, newPass, newRole);
      setNewUser("");
      setNewPass("");
      toast.success(t("Admin account created"));
      void refetchAdmins();
      void refetchAudit();
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Failed to create admin";
      setFormError(msg);
      toast.error(msg);
    }
  };

  const handleDeleteAdmin = async (id: string) => {
    try {
      await api.deleteAdmin(id);
      toast.success(t("Admin account removed"));
      void refetchAdmins();
      void refetchAudit();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Delete failed"));
    }
  };

  const startTotpEnroll = async () => {
    try {
      const res = await api.enrollTotp();
      setTotpEnrollment(res);
      setTotpDrawerOpen(true);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("2FA enrollment failed"));
    }
  };

  const confirmTotp = async (e: FormEvent) => {
    e.preventDefault();
    try {
      await api.verifyTotp(verifyCode);
      toast.success(t("Two-factor authentication enabled"));
      setTotpDrawerOpen(false);
      setVerifyCode("");
      onAdminUpdated();
      void refetchAudit();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Invalid TOTP code"));
    }
  };

  const disableTotp = async () => {
    try {
      await api.disableTotp();
      toast.warning(t("Two-factor authentication disabled"));
      onAdminUpdated();
      void refetchAudit();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Failed to disable 2FA"));
    }
  };

  const toBase64Url = (buf: ArrayBuffer | Uint8Array): string => {
    const bytes = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
    let bin = "";
    for (let i = 0; i < bytes.length; i += 1) {
      bin += String.fromCharCode(bytes[i]);
    }
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
  };

  const fromBase64Url = (raw: string): Uint8Array => {
    const b64 = raw.replace(/-/g, "+").replace(/_/g, "/");
    const padded = b64 + "=".repeat((4 - (b64.length % 4)) % 4);
    const bin = atob(padded);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i += 1) {
      bytes[i] = bin.charCodeAt(i);
    }
    return bytes;
  };

  const handleRegisterPasskey = async () => {
    if (typeof window === "undefined" || !window.PublicKeyCredential) {
      toast.error(t("WebAuthn Passkeys are not supported in this browser"));
      return;
    }
    setRegisteringPasskey(true);
    try {
      const start = await api.passkeyRegisterStart();
      const cred = (await navigator.credentials.create({
        publicKey: {
          challenge: fromBase64Url(start.challenge) as BufferSource,
          rp: { name: "Didvan", id: window.location.hostname },
          user: {
            id: new TextEncoder().encode(start.user_id),
            name: start.username,
            displayName: start.username,
          },
          pubKeyCredParams: [
            { type: "public-key", alg: -7 },
            { type: "public-key", alg: -8 },
          ],
          excludeCredentials: start.exclude_credentials.map((id) => ({
            type: "public-key",
            id: fromBase64Url(id) as BufferSource,
          })),
          authenticatorSelection: {
            residentKey: "preferred",
            userVerification: "preferred",
          },
          timeout: 60_000,
        },
      })) as PublicKeyCredential | null;

      if (!cred) {
        toast.error(t("Passkey registration cancelled"));
        return;
      }
      const resp = cred.response as AuthenticatorAttestationResponse;
      const spki = typeof resp.getPublicKey === "function" ? resp.getPublicKey() : null;
      if (!spki) {
        toast.error(t("Browser did not expose SPKI public key for this passkey"));
        return;
      }
      await api.passkeyRegisterFinish({
        label: passkeyLabel.trim() || "Security Key",
        credential_id: cred.id,
        client_data_json_b64: toBase64Url(resp.clientDataJSON),
        public_key_spki_b64: toBase64Url(spki),
      });
      toast.success(t("Passkey registered"));
      setPasskeyLabel("Hardware Security Key");
      void refetchPasskeys();
      void refetchAudit();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Passkey registration failed"));
    } finally {
      setRegisteringPasskey(false);
    }
  };

  return (
    <motion.div
      variants={STAGGER_CONTAINER}
      initial="hidden"
      animate="show"
      className="space-y-5"
    >
      <motion.div variants={STAGGER_ITEM}>
        <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
          {t("security.title")}
        </h1>
        <p className="text-xs text-[#6E6E6E]">
          {t("security.subtitle")}
        </p>
      </motion.div>

      <InlineAlert message={formError} onDismiss={() => setFormError(null)} />

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Card className="lg:col-span-5 p-5 space-y-3 hover-lift">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-medium">
              {currentAdmin.totp_enabled ? (
                <ShieldCheck className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
              ) : (
                <ShieldAlert className="h-4 w-4 text-[#F08700]" strokeWidth={1.75} />
              )}
              {fa ? "احراز هویت دو مرحله‌ای (2FA)" : "Two-Factor Authentication"}
            </div>
            <Badge tone={currentAdmin.totp_enabled ? "blue" : "orange"}>
              {currentAdmin.totp_enabled
                ? fa
                  ? "فعال"
                  : "Enabled"
                : fa
                  ? "غیرفعال"
                  : "Disabled"}
            </Badge>
          </div>
          <p className="text-xs text-[#6E6E6E] leading-relaxed">{t("Require RFC 6238 authenticator codes on sign-in with 8 encrypted single-use recovery codes.")}</p>
          <div className="pt-1">
            {currentAdmin.totp_enabled ? (
              <Button size="sm" variant="danger" onClick={disableTotp}>{t("Disable 2FA")}</Button>
            ) : (
              <Button size="sm" onClick={startTotpEnroll}>{t("Enroll TOTP 2FA")}</Button>
            )}
          </div>
        </Card>

        {currentAdmin.role === "super_admin" && (
          <Card className="lg:col-span-7 p-5 space-y-3 hover-lift">
            <div className="flex items-center gap-2 text-sm font-medium">
              <UserPlus className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Create Operator Account")}</div>
            <form onSubmit={handleCreateAdmin} className="space-y-3">
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                <Input
                  required
                  value={newUser}
                  onChange={(e) => setNewUser(e.target.value)}
                  placeholder={t("Username")}
                />
                <AppSelect
                  value={newRole}
                  onValueChange={(v) => setNewRole(v as AdminRole)}
                  options={[
                    { value: "read_only", label: t("Read Only") },
                    { value: "reseller", label: t("Reseller") },
                    { value: "admin", label: t("Admin") },
                    { value: "super_admin", label: t("Super Admin") },
                  ]}
                />
              </div>
              <PasswordStrengthInput
                value={newPass}
                onChange={setNewPass}
                placeholder={t("Password (min 8 characters)")}
                showStrength
              />
              <Button size="sm" type="submit">{t("Create Account")}</Button>
            </form>
          </Card>
        )}
      </motion.div>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-5 space-y-3">
          {currentAdmin.role==="super_admin"&&<OperatorAccess admins={admins??[]}/>}
          <div className="text-sm font-medium">{t("Operator Accounts")}</div>
          <div className="overflow-x-auto">
            <table className="w-full text-xs text-start">
              <thead className="text-[#6E6E6E] border-b border-[#6E6E6E]/25">
                <tr>
                  <th className="py-2 text-start font-medium">{t("Username")}</th>
                  <th className="py-2 text-start font-medium">{t("Role")}</th>
                  <th className="py-2 text-start font-medium">2FA</th>
                  <th className="py-2 text-start font-medium">{t("Last login")}</th>
                  <th className="py-2 text-end font-medium">{t("Actions")}</th>
                </tr>
              </thead>
              <tbody ref={adminRowsRef} className="divide-y divide-[#6E6E6E]/20">
                {(admins ?? []).map((adm) => (
                  <tr key={adm.id}>
                    <td className="py-2.5 font-medium text-[#FDFDFD]">{adm.username}</td>
                    <td className="py-2.5 font-mono text-[#6E6E6E]">{adm.role}</td>
                    <td className="py-2.5">
                      <Badge tone={adm.totp_enabled ? "blue" : "grey"}>
                        {adm.totp_enabled ? "TOTP" : "Off"}
                      </Badge>
                    </td>
                    <td className="py-2.5 font-mono text-[#6E6E6E]">
                      {adm.last_login_at ? new Date(adm.last_login_at).toLocaleString() : "Never"}
                    </td>
                    <td className="py-2.5 text-end">
                      {currentAdmin.role === "super_admin" && adm.id !== currentAdmin.id && (
                        <Button
                          size="icon"
                          variant="ghost"
                          onClick={() => handleDeleteAdmin(adm.id)}
                          title={t("Delete admin")}
                        >
                          <Trash2 className="h-3.5 w-3.5 text-[#F08700]" strokeWidth={1.75} />
                        </Button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2 text-sm font-medium">
              <Fingerprint className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("WebAuthn Passkeys")}</div>
            <div className="flex items-center gap-2">
              <Input
                value={passkeyLabel}
                onChange={(e) => setPasskeyLabel(e.target.value)}
                placeholder={t("Passkey Label")}
                className="h-8 w-48 text-xs"
              />
              <Button size="sm" onClick={handleRegisterPasskey} disabled={registeringPasskey}>
                {registeringPasskey
                  ? fa
                    ? "در انتظار..."
                    : "Waiting..."
                  : fa
                    ? "ثبت کلید امنیتی"
                    : "Register Passkey"}
              </Button>
            </div>
          </div>
          {(passkeys ?? []).length === 0 ? (
            <div className="text-xs text-[#6E6E6E]">{t("No passkeys registered for this account yet.")}</div>
          ) : (
            <div className="space-y-2">
              {(passkeys ?? []).map((pk) => (
                <div
                  key={pk.id}
                  className="flex items-center justify-between rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-4 py-2.5 text-xs"
                >
                  <div>
                    <div className="font-medium text-[#FDFDFD]">{pk.label}</div>
                    <div className="font-mono text-[#6E6E6E]">
                      Sign Count {pk.sign_count} · Added{" "}
                      {new Date(pk.created_at).toLocaleDateString()}
                    </div>
                  </div>
                  <Button
                    size="icon"
                    variant="ghost"
                    onClick={async () => {
                      await api.deletePasskey(pk.id);
                      toast.success(t("Passkey removed"));
                      void refetchPasskeys();
                    }}
                  >
                    <Trash2 className="h-4 w-4 text-[#F08700]" />
                  </Button>
                </div>
              ))}
            </div>
          )}
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-5 space-y-3">
          <div className="text-sm font-medium">{t("Recent Audit Logs")}</div>
          <div className="overflow-x-auto">
            <table className="w-full text-xs">
              <thead className="text-[#6E6E6E] border-b border-[#6E6E6E]/25">
                <tr>
                  <th className="py-2 text-start font-medium">{t("Timestamp")}</th>
                  <th className="py-2 text-start font-medium">{t("Actor")}</th>
                  <th className="py-2 text-start font-medium">{t("Action")}</th>
                  <th className="py-2 text-start font-medium">IP</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#6E6E6E]/20 font-mono">
                {(auditLogs ?? []).map((entry) => (
                  <tr key={entry.id}>
                    <td className="py-2 text-[#6E6E6E]">
                      {new Date(entry.created_at).toLocaleString()}
                    </td>
                    <td className="py-2 text-[#FDFDFD]">{entry.admin_username ?? "system"}</td>
                    <td className="py-2 text-[#007BB5]">{entry.action}</td>
                    <td className="py-2 text-[#6E6E6E]">{entry.ip_address}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      </motion.div>

      <Drawer.Root open={totpDrawerOpen} onOpenChange={setTotpDrawerOpen} direction="right">
        <Drawer.Portal>
          <Drawer.Overlay className="fixed inset-0 bg-[#161616]/80 backdrop-blur-sm z-40" />
          <Drawer.Content className="fixed top-0 bottom-0 end-0 w-full max-w-md bg-[#242424] border-s border-[#6E6E6E]/35 p-6 z-50 flex flex-col gap-4 overflow-y-auto text-[#FDFDFD]">
            <Drawer.Title className="text-base font-semibold">{t("Enroll TOTP 2FA")}</Drawer.Title>
            {totpEnrollment && (
              <>
                <CopyableField label="Base32 secret" value={totpEnrollment.secret_base32} />
                <CopyableField label="otpauth URI" value={totpEnrollment.otpauth_uri} />
                <div className="space-y-1.5">
                  <div className="text-xs font-medium text-[#FDFDFD]/75">{t("Recovery codes")}</div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5 rounded-lg border border-[#6E6E6E]/35 bg-[#161616] p-3 font-mono text-xs text-[#FDFDFD]">
                    {totpEnrollment.recovery_codes.map((code) => (
                      <div key={code}>{code}</div>
                    ))}
                  </div>
                </div>
                <form onSubmit={confirmTotp} className="space-y-3 pt-2">
                  <Input
                    required
                    value={verifyCode}
                    onChange={(e) => setVerifyCode(e.target.value)}
                    placeholder={t("Enter 6-digit code to activate")}
                    className="font-mono tracking-widest"
                  />
                  <Button type="submit" className="w-full">{t("Verify And Enable 2FA")}</Button>
                </form>
              </>
            )}
          </Drawer.Content>
        </Drawer.Portal>
      </Drawer.Root>
    </motion.div>
  );
}
