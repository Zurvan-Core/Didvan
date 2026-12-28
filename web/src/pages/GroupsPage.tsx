import NumberFlow from "@number-flow/react";
import { useQuery } from "@tanstack/react-query";
import { Layers, Network, Pencil, Plus, Search, Trash2, Users, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { type FormEvent, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { toast } from "sonner";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import {
  type InboundGroupRecord,
  opsApi,
  proxyApi,
} from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_TACTILE } from "@/lib/motion";
import { formatBytes } from "@/lib/utils";

export function GroupsPage() {
  const { t, locale } = useI18n();
  const [disabled,setDisabled]=useState(false);
  const [search, setSearch] = useState("");
  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState<InboundGroupRecord | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [selectedInbounds, setSelectedInbounds] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);

  const [clientsGroup, setClientsGroup] = useState<InboundGroupRecord | null>(null);
  const [selectedUsers, setSelectedUsers] = useState<string[]>([]);
  const [userSearch, setUserSearch] = useState("");
  const [savingUsers, setSavingUsers] = useState(false);

  const { data: groups = [], refetch: refetchGroups } = useQuery({
    queryKey: ["inbound-groups"],
    queryFn: proxyApi.listInboundGroups,
  });

  const { data: inbounds = [] } = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
  });

  const { data: users = [], refetch: refetchUsers } = useQuery({
    queryKey: ["users"],
    queryFn: opsApi.listUsers,
  });

  const inboundMap = useMemo(() => {
    const map = new Map<string, { label: string; protocol: string; port: number }>();
    for (const ib of inbounds) {
      map.set(ib.id, {
        label: ib.remark || ib.tag,
        protocol: ib.protocol.toUpperCase(),
        port: ib.port,
      });
    }
    return map;
  }, [inbounds]);

  const filteredGroups = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return groups;
    return groups.filter(
      (g) =>
        g.name.toLowerCase().includes(q) ||
        g.description.toLowerCase().includes(q),
    );
  }, [groups, search]);

  const filteredUsers = useMemo(() => {
    const q = userSearch.trim().toLowerCase();
    if (!q) return users;
    return users.filter(
      (u) =>
        u.username.toLowerCase().includes(q) ||
        (u.email?.toLowerCase().includes(q) ?? false),
    );
  }, [users, userSearch]);

  const totalAssignedUsers = useMemo(() => {
    const unique = new Set<string>();
    for (const g of groups) {
      for (const uid of g.user_ids ?? []) {
        unique.add(uid);
      }
    }
    return unique.size;
  }, [groups]);

  const totalGroupedInbounds = useMemo(() => {
    const unique = new Set<string>();
    for (const g of groups) {
      for (const id of g.inbound_ids) {
        unique.add(id);
      }
    }
    return unique.size;
  }, [groups]);

  const totalGroupTraffic = useMemo(
    () => {
      const members = new Set(groups.flatMap(g => g.user_ids ?? []));
      return users.reduce((acc, u) => members.has(u.id) ? acc + u.traffic_used_bytes : acc, 0);
    },
    [groups,users],
  );

  const openCreate = () => {
    setEditing(null);
    setDisabled(false);
    setName("");
    setDescription("");
    setSelectedInbounds([]);
    setFormError(null);
    setEditorOpen(true);
  };

  const openEdit = (g: InboundGroupRecord) => {
    setEditing(g);
    setDisabled(g.is_disabled);
    setName(g.name);
    setDescription(g.description);
    setSelectedInbounds([...g.inbound_ids]);
    setFormError(null);
    setEditorOpen(true);
  };

  const toggleInbound = (id: string) => {
    setSelectedInbounds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const handleSaveGroup = async (e: FormEvent) => {
    e.preventDefault();
    setFormError(null);
    const trimmed = name.trim();
    if (!trimmed) {
      setFormError(t("groups.nameRequired"));
      return;
    }
    setSaving(true);
    try {
      const payload = {
        name: trimmed,
        description: description.trim(),
        is_disabled: disabled,
        inbound_ids: selectedInbounds,
      };
      if (editing) {
        await proxyApi.updateInboundGroup(editing.id, payload);
        toast.success(t("groups.updated", { name: trimmed }));
      } else {
        await proxyApi.createInboundGroup(payload);
        toast.success(t("groups.created", { name: trimmed }));
      }
      setEditorOpen(false);
      void refetchGroups();
      void refetchUsers();
    } catch (err) {
      const msg = err instanceof Error ? err.message : t("Failed to save group");
      setFormError(msg);
      toast.error(msg);
    } finally {
      setSaving(false);
    }
  };

  const handleDeleteGroup = async (g: InboundGroupRecord) => {
    try {
      await proxyApi.deleteInboundGroup(g.id);
      toast.success(t("groups.deleted", { name: g.name }));
      void refetchGroups();
      void refetchUsers();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Failed to delete group"));
    }
  };

  const openManageClients = (g: InboundGroupRecord) => {
    setClientsGroup(g);
    setSelectedUsers([...(g.user_ids ?? [])]);
    setUserSearch("");
  };

  const toggleUser = (id: string) => {
    setSelectedUsers((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const handleSaveClients = async () => {
    if (!clientsGroup) return;
    setSavingUsers(true);
    try {
      await proxyApi.setInboundGroupUsers(clientsGroup.id, selectedUsers);
      toast.success(
        t("groups.clientsSynced", {
          name: clientsGroup.name,
          count: selectedUsers.length,
        }),
      );
      setClientsGroup(null);
      void refetchGroups();
      void refetchUsers();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("groups.clientsSyncFailed"));
    } finally {
      setSavingUsers(false);
    }
  };

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("groups.title")}
          </h1>
          <p className="mt-0.5 text-xs text-[#6E6E6E]">{t("groups.subtitle")}</p>
        </div>
        <Button type="button" onClick={openCreate}>
          <Plus className="h-4 w-4" />
          {t("groups.create")}
        </Button>
      </div>

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <Card className="p-4 space-y-1.5">
          <div className="flex items-center justify-between text-xs text-[#6E6E6E]">
            <span>{t("groups.kpiTotal")}</span>
            <Layers className="h-4 w-4 text-[#007BB5]" />
          </div>
          <div className="text-2xl font-semibold font-mono tabular-nums text-[#FDFDFD]">
            <NumberFlow value={groups.length} />
          </div>
        </Card>
        <Card className="p-4 space-y-1.5">
          <div className="flex items-center justify-between text-xs text-[#6E6E6E]">
            <span>{t("groups.kpiClients")}</span>
            <Users className="h-4 w-4 text-[#007BB5]" />
          </div>
          <div className="text-2xl font-semibold font-mono tabular-nums text-[#FDFDFD]">
            <NumberFlow value={totalAssignedUsers} />
          </div>
        </Card>
        <Card className="p-4 space-y-1.5">
          <div className="flex items-center justify-between text-xs text-[#6E6E6E]">
            <span>{t("groups.kpiInbounds")}</span>
            <Network className="h-4 w-4 text-[#007BB5]" />
          </div>
          <div className="text-2xl font-semibold font-mono tabular-nums text-[#FDFDFD]">
            <NumberFlow value={totalGroupedInbounds} />
          </div>
        </Card>
        <Card className="p-4 space-y-1.5">
          <div className="flex items-center justify-between text-xs text-[#6E6E6E]">
            <span>{t("groups.kpiTraffic")}</span>
            <Layers className="h-4 w-4 text-[#6E6E6E]" />
          </div>
          <div className="text-2xl font-semibold font-mono tabular-nums text-[#FDFDFD]">
            {formatBytes(totalGroupTraffic)}
          </div>
        </Card>
      </div>

      <div className="relative max-w-sm">
        <Search className="pointer-events-none absolute start-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[#6E6E6E]" />
        <Input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder={t("groups.search")}
          className="ps-9"
        />
      </div>

      {filteredGroups.length === 0 ? (
        <Card className="p-10 text-center space-y-3">
          <div className="mx-auto flex h-10 w-10 items-center justify-center rounded-xl bg-[#161616] text-[#007BB5]">
            <Layers className="h-5 w-5" />
          </div>
          <div className="text-sm font-medium text-[#FDFDFD]">{t("groups.emptyTitle")}</div>
          <p className="mx-auto max-w-md text-xs text-[#6E6E6E]">{t("groups.emptySubtitle")}</p>
          <div className="pt-1">
            <Button type="button" onClick={openCreate}>
              <Plus className="h-4 w-4" />
              {t("groups.create")}
            </Button>
          </div>
        </Card>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          {filteredGroups.map((g) => (
            <Card key={g.id} className="flex flex-col justify-between p-4 gap-4">
              <div className="space-y-3">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="truncate text-sm font-semibold text-[#FDFDFD]">{g.name} {g.is_disabled && <Badge tone="orange">{locale==="fa"?"غیرفعال":"Disabled"}</Badge>}</div>
                    {g.description && (
                      <div className="mt-0.5 line-clamp-2 text-xs text-[#6E6E6E]">
                        {g.description}
                      </div>
                    )}
                  </div>
                  <Badge tone="blue" className="shrink-0 font-mono">
                    {g.user_count ?? g.user_ids?.length ?? 0} {t("groups.clientsUnit")}
                  </Badge>
                </div>

                <div className="flex flex-wrap gap-1.5">
                  {g.inbound_ids.length === 0 ? (
                    <span className="text-[11px] text-[#6E6E6E]">{t("groups.noInbounds")}</span>
                  ) : (
                    g.inbound_ids.map((id) => {
                      const info = inboundMap.get(id);
                      if (!info) return null;
                      return (
                        <Badge key={id} tone="grey" className="font-mono text-[11px]">
                          {info.label} :{info.port}
                        </Badge>
                      );
                    })
                  )}
                </div>
              </div>

              <div className="flex items-center justify-between gap-2 border-t border-[#6E6E6E]/25 pt-3">
                <span className="text-xs font-mono text-[#6E6E6E]">
                  {formatBytes(g.traffic_used_bytes ?? 0)}
                </span>
                <div className="flex items-center gap-1.5">
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    onClick={() => openManageClients(g)}
                  >
                    <Users className="h-3.5 w-3.5" />
                    {t("groups.assignClients")}
                  </Button>
                  <motion.button
                    type="button"
                    whileTap={{ scale: 0.92 }}
                    transition={SPRING_TACTILE}
                    onClick={() => openEdit(g)}
                    title={t("common.edit")}
                    className="inline-flex h-8 w-8 items-center justify-center rounded-lg bg-transparent text-[#FDFDFD]/75 hover:text-[#FDFDFD] border-0 cursor-pointer"
                  >
                    <Pencil className="h-3.5 w-3.5" />
                  </motion.button>
                  <motion.button
                    type="button"
                    whileTap={{ scale: 0.92 }}
                    transition={SPRING_TACTILE}
                    onClick={() => void handleDeleteGroup(g)}
                    title={t("common.delete")}
                    className="inline-flex h-8 w-8 items-center justify-center rounded-lg bg-transparent text-[#F08700] hover:text-[#FDFDFD] border-0 cursor-pointer"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </motion.button>
                </div>
              </div>
            </Card>
          ))}
        </div>
      )}

      {createPortal(
        <AnimatePresence>
          {editorOpen && (
            <motion.div
              key="group-editor-backdrop"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.16 }}
              className="fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4"
              onClick={() => setEditorOpen(false)}
            >
              <motion.form
                initial={{ opacity: 0, scale: 0.96 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.96 }}
                transition={{ duration: 0.18, ease: EASE_OUT }}
                onClick={(e) => e.stopPropagation()}
                onSubmit={(e) => void handleSaveGroup(e)}
                className="w-full max-w-lg rounded-xl border border-[#6E6E6E]/35 bg-[#242424] p-5 space-y-4 shadow-2xl"
              >
                <div className="flex items-center justify-between">
                  <h2 className="text-base font-semibold text-[#FDFDFD]">
                    {editing ? t("inbounds.editGroup") : t("groups.create")}
                  </h2>
                  <button
                    type="button"
                    onClick={() => setEditorOpen(false)}
                    className="border-0 bg-transparent text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer"
                  >
                    <X className="h-4 w-4" />
                  </button>
                </div>

                <label className="flex items-center justify-between gap-4 text-sm">
                  {locale==="fa"?"اعطای دسترسی از طریق این گروه":"Grant access through this group"}
                  <Switch checked={!disabled} onCheckedChange={v=>setDisabled(!v)}/>
                </label>
                {formError && <InlineAlert message={formError} />}

                <div className="space-y-3">
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#FDFDFD]/85">
                      {t("inbounds.groupName")}
                    </label>
                    <Input
                      value={name}
                      onChange={(e) => setName(e.target.value)}
                      placeholder={t("groups.namePlaceholder")}
                      autoFocus
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#FDFDFD]/85">
                      {t("inbounds.groupDesc")}
                    </label>
                    <Input
                      value={description}
                      onChange={(e) => setDescription(e.target.value)}
                      placeholder={t("groups.descPlaceholder")}
                    />
                  </div>
                  <div className="space-y-2">
                    <div className="flex items-center justify-between">
                      <label className="text-xs font-medium text-[#FDFDFD]/85">
                        {t("inbounds.groupMembers")}
                      </label>
                      <div className="flex items-center gap-2 text-[11px]">
                        <button
                          type="button"
                          onClick={() => setSelectedInbounds(inbounds.map((i) => i.id))}
                          className="border-0 bg-transparent text-[#007BB5] hover:underline cursor-pointer"
                        >
                          {t("users.selectAll")}
                        </button>
                        <button
                          type="button"
                          onClick={() => setSelectedInbounds([])}
                          className="border-0 bg-transparent text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer"
                        >
                          {t("users.clearAll")}
                        </button>
                      </div>
                    </div>
                    <div className="max-h-56 overflow-y-auto rounded-lg border border-[#6E6E6E]/30 bg-[#161616] divide-y divide-[#6E6E6E]/20">
                      {inbounds.length === 0 ? (
                        <div className="p-4 text-center text-xs text-[#6E6E6E]">
                          {t("groups.noInboundsAvailable")}
                        </div>
                      ) : (
                        inbounds.map((ib) => (
                          <div
                            key={ib.id}
                            className="flex items-center justify-between gap-3 px-3 py-2.5"
                          >
                            <div className="min-w-0">
                              <div className="truncate text-xs font-medium text-[#FDFDFD]">
                                {ib.remark || ib.tag}
                              </div>
                              <div className="text-[11px] font-mono text-[#6E6E6E]">
                                {ib.protocol.toUpperCase()} · :{ib.port}
                              </div>
                            </div>
                            <Switch
                              checked={selectedInbounds.includes(ib.id)}
                              onCheckedChange={() => toggleInbound(ib.id)}
                            />
                          </div>
                        ))
                      )}
                    </div>
                  </div>
                </div>

                <div className="flex items-center justify-end gap-2 pt-1">
                  <Button type="button" variant="secondary" onClick={() => setEditorOpen(false)}>
                    {t("common.cancel")}
                  </Button>
                  <Button type="submit" disabled={saving}>
                    {saving ? t("users.saving") : t("common.save")}
                  </Button>
                </div>
              </motion.form>
            </motion.div>
          )}
        </AnimatePresence>,
        document.body,
      )}

      {createPortal(
        <AnimatePresence>
          {clientsGroup && (
            <motion.div
              key="group-clients-backdrop"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.16 }}
              className="fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4"
              onClick={() => setClientsGroup(null)}
            >
              <motion.div
                initial={{ opacity: 0, scale: 0.96 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.96 }}
                transition={{ duration: 0.18, ease: EASE_OUT }}
                onClick={(e) => e.stopPropagation()}
                className="w-full max-w-lg rounded-xl border border-[#6E6E6E]/35 bg-[#242424] p-5 space-y-4 shadow-2xl"
              >
                <div className="flex items-center justify-between">
                  <div>
                    <h2 className="text-base font-semibold text-[#FDFDFD]">
                      {t("groups.assignClientsTitle", { name: clientsGroup.name })}
                    </h2>
                    <p className="mt-0.5 text-xs text-[#6E6E6E]">
                      {t("groups.assignClientsSubtitle")}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => setClientsGroup(null)}
                    className="border-0 bg-transparent text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer"
                  >
                    <X className="h-4 w-4" />
                  </button>
                </div>

                <div className="flex items-center justify-between gap-2">
                  <div className="relative flex-1">
                    <Search className="pointer-events-none absolute start-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[#6E6E6E]" />
                    <Input
                      value={userSearch}
                      onChange={(e) => setUserSearch(e.target.value)}
                      placeholder={t("users.search")}
                      className="ps-9 h-9"
                    />
                  </div>
                  <div className="flex items-center gap-2 text-[11px] shrink-0">
                    <button
                      type="button"
                      onClick={() => setSelectedUsers(users.map((u) => u.id))}
                      className="border-0 bg-transparent text-[#007BB5] hover:underline cursor-pointer"
                    >
                      {t("users.selectAll")}
                    </button>
                    <button
                      type="button"
                      onClick={() => setSelectedUsers([])}
                      className="border-0 bg-transparent text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer"
                    >
                      {t("users.clearAll")}
                    </button>
                  </div>
                </div>

                <div className="max-h-72 overflow-y-auto rounded-lg border border-[#6E6E6E]/30 bg-[#161616] divide-y divide-[#6E6E6E]/20">
                  {filteredUsers.length === 0 ? (
                    <div className="p-4 text-center text-xs text-[#6E6E6E]">
                      {t("groups.noClientsAvailable")}
                    </div>
                  ) : (
                    filteredUsers.map((u) => (
                      <div
                        key={u.id}
                        className="flex items-center justify-between gap-3 px-3 py-2.5"
                      >
                        <div className="min-w-0">
                          <div className="truncate text-xs font-medium text-[#FDFDFD]">
                            {u.username}
                          </div>
                          <div className="text-[11px] font-mono text-[#6E6E6E]">
                            {formatBytes(u.traffic_used_bytes)}
                          </div>
                        </div>
                        <Switch
                          checked={selectedUsers.includes(u.id)}
                          onCheckedChange={() => toggleUser(u.id)}
                        />
                      </div>
                    ))
                  )}
                </div>

                <div className="flex items-center justify-between pt-1">
                  <span className="text-xs text-[#6E6E6E]">
                    {selectedUsers.length} {t("users.selected")}
                  </span>
                  <div className="flex items-center gap-2">
                    <Button
                      type="button"
                      variant="secondary"
                      onClick={() => setClientsGroup(null)}
                    >
                      {t("common.cancel")}
                    </Button>
                    <Button
                      type="button"
                      disabled={savingUsers}
                      onClick={() => void handleSaveClients()}
                    >
                      {savingUsers ? t("users.saving") : t("users.saveSync")}
                    </Button>
                  </div>
                </div>
              </motion.div>
            </motion.div>
          )}
        </AnimatePresence>,
        document.body,
      )}
    </div>
  );
}
