import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";
import { Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { ConfirmAction } from "@/components/confirm-action";
import { api, apiFetch, proxyApi } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { formatBytes } from "@/lib/utils";

type Metric = { name: string; bytes_up: number; bytes_down: number };
type RuntimeUser = { id: string; inbound_tag: string };

export function CoreInventory() {
  const { locale } = useI18n();
  const fa = locale === "fa";
  const { data: auth } = useQuery({
    queryKey: ["auth-status"],
    queryFn: api.authStatus,
  });
  const enabled = ["admin", "super_admin"].includes(auth?.admin?.role ?? "");
  const stats = useQuery({
    queryKey: ["core-stats"],
    queryFn: () =>
      apiFetch<{ users: Metric[]; inbounds: Metric[] }>("/zurvan/stats"),
    enabled,
  });
  const clients = useQuery({
    queryKey: ["core-clients"],
    queryFn: async () =>
      (await apiFetch<RuntimeUser[]>("/zurvan/users")).map(
        ({ id, inbound_tag }) => ({ id, inbound_tag }),
      ),
    enabled,
  });
  const listeners = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
    enabled,
  });
  const certs = useQuery({
    queryKey: ["certificates"],
    queryFn: proxyApi.listCertificates,
    enabled,
  });
  const [busy, setBusy] = useState(false);
  if (!enabled) return null;
  const unmanaged = listeners.data?.length === 0 && !listeners.error;
  const metrics = (items: Metric[] = []) => (
    <div className="max-h-60 overflow-auto">
      {items.map((m) => (
        <div key={m.name} className="flex flex-wrap justify-between gap-2 py-2">
          <bdi>{m.name}</bdi>
          <span dir="ltr">
            ↑ {formatBytes(m.bytes_up)} · ↓ {formatBytes(m.bytes_down)}
          </span>
        </div>
      ))}
      {!items.length && "—"}
    </div>
  );
  return (
    <div className="grid gap-4 text-xs lg:grid-cols-2">
      <Card className="space-y-3 p-4">
        <div className="flex items-center justify-between">
          <strong>{fa ? "مصرف ثبت‌شده در هسته" : "Core traffic"}</strong>
          <Button
            size="sm"
            disabled={stats.isFetching}
            onClick={() => void stats.refetch()}
          >
            {fa ? "به‌روزرسانی" : "Refresh"}
          </Button>
        </div>
        <InlineAlert message={stats.error?.message ?? null} />
        <h3>{fa ? "اینباندها" : "Inbounds"}</h3>
        {metrics(stats.data?.inbounds)}
        <h3>{fa ? "کاربران" : "Users"}</h3>
        {metrics(stats.data?.users)}
      </Card>
      <Card className="space-y-3 p-4">
        <strong>{fa ? "کاربران پویای هسته" : "Runtime users"}</strong>
        <InlineAlert
          message={clients.error?.message ?? listeners.error?.message ?? null}
        />
        {!unmanaged && (
          <p>
            {fa
              ? "کاربران مدیریت‌شده را در صفحهٔ کلاینت‌ها ویرایش کنید."
              : "Manage provisioned accounts under Clients."}
          </p>
        )}
        <div className="max-h-52 overflow-auto">
          {clients.data?.map((u) => (
            <div
              className="flex items-center justify-between gap-2 py-2"
              key={u.id + u.inbound_tag}
            >
              <bdi>
                {u.id} · {u.inbound_tag}
              </bdi>
              {unmanaged && (
                <ConfirmAction
                  label={fa ? "حذف" : "Remove"}
                  description={u.id + " · " + u.inbound_tag}
                  run={async () => {
                    await apiFetch(
                      "/zurvan/users/" + encodeURIComponent(u.id),
                      { method: "DELETE" },
                    );
                    await clients.refetch();
                  }}
                />
              )}
            </div>
          ))}
        </div>
        {unmanaged && (
          <form
            className="space-y-2"
            onSubmit={async (e) => {
              e.preventDefault();
              const form = e.currentTarget;
              setBusy(true);
              try {
                await apiFetch("/zurvan/users", {
                  method: "POST",
                  body: JSON.stringify(Object.fromEntries(new FormData(form))),
                });
                form.reset();
                await clients.refetch();
              } catch (e) {
                toast.error(String(e));
              } finally {
                setBusy(false);
              }
            }}
          >
            <Input required name="id" placeholder={fa ? "شناسه" : "ID"} />
            <Input
              required
              name="inbound_tag"
              placeholder={fa ? "برچسب اینباند" : "Inbound tag"}
            />
            <Input
              required
              name="credential"
              type="password"
              autoComplete="new-password"
              placeholder={fa ? "اطلاعات اتصال" : "Credential"}
            />
            <Button type="submit" disabled={busy}>
              {fa ? "افزودن کاربر موقت" : "Add runtime user"}
            </Button>
          </form>
        )}
      </Card>
      <Card className="space-y-3 p-4 lg:col-span-2">
        <strong>
          {fa ? "گواهی‌های ذخیره‌شده" : "Certificate vault"} (
          {certs.data?.length ?? "—"})
        </strong>
        <InlineAlert message={certs.error?.message ?? null} />
        {certs.data?.map((c) => (
          <div
            key={c.id}
            className="flex flex-wrap items-center justify-between gap-2"
          >
            <bdi>
              {c.domain} · {c.provider} ·{" "}
              {new Date(c.expires_at).toLocaleDateString(fa ? "fa-IR" : "en")}
            </bdi>
            <ConfirmAction
              label={fa ? "حذف از مخزن" : "Remove from vault"}
              description={
                c.domain +
                " · " +
                (fa
                  ? "قبل از حذف، وابستگی ورودی‌ها را بررسی کنید."
                  : "Check listener dependencies first.")
              }
              run={async () => {
                await proxyApi.deleteCertificate(c.id);
                await certs.refetch();
              }}
            />
          </div>
        ))}
      </Card>
    </div>
  );
}
