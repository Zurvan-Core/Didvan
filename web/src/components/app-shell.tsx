import {
  BarChart3,
  BookOpen,
  ChevronDown,
  Command as CommandIcon,
  Cpu,
  FileCode2,
  Flame,
  Globe,
  KeyRound,
  Layers,
  LayoutDashboard,
  LogOut,
  Menu,
  Network,
  PanelLeftClose,
  PanelLeftOpen,
  Route,
  Server,
  Settings,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Star,
  Users,
  Waypoints,
  X,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useState, type ReactNode } from "react";
import { Badge, Button } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { getBasePath, systemApi, type AdminView } from "@/lib/api";
import { useI18n, type Locale } from "@/lib/i18n";
import { EASE_OUT, SPRING_RAIL, SPRING_TACTILE } from "@/lib/motion";
import { cn } from "@/lib/utils";

interface NavSubItem {
  path: string;
  labelKey: string;
  icon: typeof LayoutDashboard;
}

interface NavGroup {
  id: string;
  path: string;
  labelKey: string;
  icon: typeof LayoutDashboard;
  children?: NavSubItem[];
}

const NAV_GROUPS: NavGroup[] = [
  {
    id: "overview",
    path: "/",
    labelKey: "nav.overview",
    icon: LayoutDashboard,
    children: [
      { path: "/", labelKey: "nav.overviewDashboard", icon: LayoutDashboard },
      { path: "/quality-control", labelKey: "nav.qualityControl", icon: BarChart3 },
    ],
  },
  {
    id: "inbounds",
    path: "/inbounds",
    labelKey: "nav.inbounds",
    icon: Network,
  },
  {
    id: "groups",
    path: "/groups",
    labelKey: "nav.groups",
    icon: Layers,
  },
  {
    id: "clients",
    path: "/users",
    labelKey: "nav.users",
    icon: Users,
  },
  {
    id: "zurvan",
    path: "/zurvan",
    labelKey: "nav.zurvanConfigs",
    icon: SlidersHorizontal,
    children: [
      { path: "/zurvan", labelKey: "nav.zurvan", icon: Cpu },
      { path: "/outbounds", labelKey: "nav.outbounds", icon: Waypoints },
      { path: "/routing", labelKey: "nav.routing", icon: Route },
      { path: "/config", labelKey: "nav.config", icon: FileCode2 },
    ],
  },
  {
    id: "nodes",
    path: "/nodes",
    labelKey: "nav.nodes",
    icon: Server,
  },
  {
    id: "api-docs",
    path: "/api-docs",
    labelKey: "nav.apiDocs",
    icon: BookOpen,
  },
  {
    id: "settings",
    path: "/settings",
    labelKey: "nav.settings",
    icon: Settings,
    children: [
      { path: "/settings", labelKey: "nav.panelSettings", icon: SlidersHorizontal },
      { path: "/security", labelKey: "nav.security", icon: ShieldCheck },
      { path: "/api-keys", labelKey: "nav.apiKeys", icon: KeyRound },
      { path: "/operations", labelKey: "nav.operations", icon: Flame },
      { path: "/system", labelKey: "nav.system", icon: Settings2 },
    ],
  },
];

function groupContainsPath(group: NavGroup, path: string): boolean {
  if (group.path === path) return true;
  return Boolean(group.children?.some((c) => c.path === path));
}

export function AppShell({
  currentPath,
  admin,
  wsConnected,
  onNavigate,
  onOpenCommand,
  onLogout,
  children,
}: {
  currentPath: string;
  admin: AdminView;
  wsConnected: boolean;
  onNavigate: (path: string) => void;
  onOpenCommand: () => void;
  onLogout: () => void;
  children: ReactNode;
}) {
  const { t, dir, locale, setLocale } = useI18n();
  const { data: ghRepo } = useQuery({
    queryKey: ["github-stars"],
    queryFn: systemApi.githubStars,
    staleTime: 30 * 60 * 1000,
  });
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    return localStorage.getItem("didvan_sidebar_collapsed") === "1";
  });
  const [openGroups, setOpenGroups] = useState<Record<string, boolean>>(() => {
    const initial: Record<string, boolean> = { zurvan: false, settings: false };
    for (const g of NAV_GROUPS) {
      if (g.children && groupContainsPath(g, currentPath)) {
        initial[g.id] = true;
      }
    }
    return initial;
  });

  useEffect(() => {
    localStorage.setItem("didvan_sidebar_collapsed", collapsed ? "1" : "0");
  }, [collapsed]);

  useEffect(() => {
    for (const g of NAV_GROUPS) {
      if (g.children && groupContainsPath(g, currentPath)) {
        setOpenGroups((prev) => (prev[g.id] ? prev : { ...prev, [g.id]: true }));
      }
    }
  }, [currentPath]);

  const toggleGroup = (id: string) => {
    setOpenGroups((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const renderNavList = (isMobile: boolean) => {
    const isIconOnly = !isMobile && collapsed;

    return (
      <nav className="flex-1 p-2.5 space-y-1 overflow-y-auto overflow-x-hidden">
        {NAV_GROUPS.map((group) => {
          const Icon = group.icon;
          const hasChildren = Boolean(group.children && group.children.length > 0);
          const isGroupOpen = Boolean(openGroups[group.id]);
          const isLeafActive = !hasChildren && currentPath === group.path;
          const isChildActive = hasChildren && groupContainsPath(group, currentPath);

          return (
            <div key={group.id} className="space-y-1">
              <motion.button
                type="button"
                title={isIconOnly ? t(group.labelKey) : undefined}
                whileTap={{ scale: 0.97 }}
                transition={SPRING_TACTILE}
                onClick={() => {
                  if (hasChildren && !isIconOnly) {
                    toggleGroup(group.id);
                  } else {
                    onNavigate(group.path);
                    if (isMobile) setMobileMenuOpen(false);
                  }
                }}
                className={cn(
                  "relative w-full flex items-center rounded-lg text-sm transition-[color,background-color] duration-150 select-none cursor-pointer border-0",
                  isIconOnly ? "justify-center px-0 py-2.5" : "justify-between px-3 py-2.5",
                  isLeafActive || (isIconOnly && isChildActive)
                    ? "text-[#FDFDFD] font-medium"
                    : isChildActive
                      ? "text-[#FDFDFD] font-medium bg-[#242424]"
                      : "text-[#FDFDFD]/75 hover:text-[#FDFDFD] hover:bg-[#242424]",
                )}
              >
                {(isLeafActive || (isIconOnly && isChildActive)) && !isMobile && (
                  <motion.div
                    layoutId="didvan-nav-rail"
                    transition={SPRING_RAIL}
                    className="absolute inset-0 rounded-lg bg-[#007BB5]"
                  />
                )}
                {(isLeafActive || (isIconOnly && isChildActive)) && isMobile && (
                  <div className="absolute inset-0 rounded-lg bg-[#007BB5]" />
                )}

                <span className="relative z-10 flex items-center gap-2.5 min-w-0">
                  <Icon
                    className={cn(
                      "h-4 w-4 shrink-0 transition-[color] duration-150",
                      isLeafActive || isChildActive ? "text-[#FDFDFD]" : "text-[#6E6E6E]",
                    )}
                    strokeWidth={isLeafActive || isChildActive ? 2 : 1.75}
                  />
                  {!isIconOnly && <span className="truncate">{t(group.labelKey)}</span>}
                </span>

                {hasChildren && !isIconOnly && (
                  <motion.span
                    animate={{ rotate: isGroupOpen ? 180 : 0 }}
                    transition={{ duration: 0.18, ease: EASE_OUT }}
                    className="relative z-10 text-[#6E6E6E]"
                  >
                    <ChevronDown className="h-3.5 w-3.5" strokeWidth={1.75} />
                  </motion.span>
                )}
              </motion.button>

              <AnimatePresence initial={false}>
                {hasChildren && isGroupOpen && !isIconOnly && (
                  <motion.div
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: "auto" }}
                    exit={{ opacity: 0, height: 0 }}
                    transition={{ duration: 0.2, ease: EASE_OUT }}
                    className="overflow-hidden"
                  >
                    <div className="ms-3.5 ps-2.5 border-s border-[#6E6E6E]/25 space-y-0.5 py-0.5">
                      {group.children!.map((sub) => {
                        const SubIcon = sub.icon;
                        const active = currentPath === sub.path;
                        const label = t(sub.labelKey);
                        return (
                          <motion.button
                            key={sub.path}
                            type="button"
                            whileTap={{ scale: 0.97 }}
                            transition={SPRING_TACTILE}
                            onClick={() => {
                              onNavigate(sub.path);
                              if (isMobile) setMobileMenuOpen(false);
                            }}
                            className={cn(
                              "relative w-full flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-[13px] transition-[color,background-color] duration-150 select-none cursor-pointer border-0",
                              active
                                ? "text-[#FDFDFD] font-medium"
                                : "text-[#FDFDFD]/65 hover:text-[#FDFDFD] hover:bg-[#242424]",
                            )}
                          >
                            {active && !isMobile && (
                              <motion.div
                                layoutId="didvan-nav-rail"
                                transition={SPRING_RAIL}
                                className="absolute inset-0 rounded-lg bg-[#007BB5]"
                              />
                            )}
                            {active && isMobile && (
                              <div className="absolute inset-0 rounded-lg bg-[#007BB5]" />
                            )}
                            <SubIcon
                              className={cn(
                                "relative z-10 h-3.5 w-3.5 shrink-0",
                                active ? "text-[#FDFDFD]" : "text-[#6E6E6E]",
                              )}
                              strokeWidth={active ? 2 : 1.75}
                            />
                            <span className="relative z-10 truncate">{label}</span>
                          </motion.button>
                        );
                      })}
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>
            </div>
          );
        })}
      </nav>
    );
  };

  return (
    <div className="h-[100dvh] overflow-hidden flex bg-[#1D1D1D] text-[#FDFDFD]">
      <motion.aside
        initial={false}
        animate={{ width: collapsed ? 72 : 256 }}
        transition={{ duration: 0.22, ease: EASE_OUT }}
        className="hidden md:flex h-full shrink-0 border-e border-[#6E6E6E]/25 bg-[#161616] flex-col overflow-hidden"
      >
        <div
          className={cn(
            "h-14 flex items-center border-b border-[#6E6E6E]/25 shrink-0",
            collapsed ? "justify-center px-2" : "justify-between px-3.5",
          )}
        >
          {!collapsed && (
            <div className="flex items-center gap-2.5 min-w-0">
              <img
                src={`${getBasePath()}/logo.png`}
                alt="Didvan"
                className="h-8 w-8 shrink-0 rounded-lg object-cover"
              />
              <div className="min-w-0">
                <div className="text-sm font-semibold tracking-tight leading-none truncate">
                  Didvan
                </div>
              </div>
            </div>
          )}

          <motion.button
            type="button"
            whileTap={{ scale: 0.92 }}
            transition={SPRING_TACTILE}
            onClick={() => setCollapsed((c) => !c)}
            title={collapsed ? t("shell.expandSidebar") : t("shell.minimizeSidebar")}
            aria-label={collapsed ? t("shell.expandSidebar") : t("shell.minimizeSidebar")}
            className="h-8 w-8 shrink-0 rounded-lg border-0 bg-transparent flex items-center justify-center text-[#6E6E6E] hover:text-[#FDFDFD] hover:bg-[#242424] transition-[background-color,color] duration-150 cursor-pointer"
          >
            {collapsed ? (
              <PanelLeftOpen className="h-4 w-4" strokeWidth={1.75} />
            ) : (
              <PanelLeftClose className="h-4 w-4" strokeWidth={1.75} />
            )}
          </motion.button>
        </div>

        {renderNavList(false)}

        <div className="px-2.5 pb-2.5 shrink-0">
          <a
            href={ghRepo?.url ?? "https://github.com/Zurvan-Core/Didvan"}
            target="_blank"
            rel="noopener noreferrer"
            title={locale === "fa" ? "حمایت از پروژه در گیت‌هاب (ستاره بدهید)" : "Star Didvan on GitHub"}
            className={cn(
              "group flex items-center rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] hover:border-[#F08700]/60 hover:bg-[#242424] transition-colors",
              collapsed ? "justify-center p-2" : "justify-between px-3 py-2 gap-2",
            )}
          >
            <span className="flex items-center gap-2 min-w-0">
              <Star className="h-3.5 w-3.5 shrink-0 text-[#F08700] group-hover:fill-[#F08700] transition-colors" />
              {!collapsed && (
                <span className="text-[11px] font-medium text-[#FDFDFD]/85 truncate">
                  {locale === "fa" ? "ستاره در گیت‌هاب" : "Star on GitHub"}
                </span>
              )}
            </span>
            {!collapsed && (
              <span className="rounded-md bg-[#242424] group-hover:bg-[#161616] px-1.5 py-0.5 text-[10px] font-mono text-[#F08700] shrink-0">
                ★ {ghRepo?.stars ?? "—"}
              </span>
            )}
          </a>
        </div>

        <div className="p-3 border-t border-[#6E6E6E]/25 shrink-0">
          <div
            className={cn(
              "flex items-center gap-2 text-xs",
              collapsed ? "justify-center" : "justify-between",
            )}
          >
            {!collapsed && (
              <div className="min-w-0">
                <div className="font-medium text-sm text-[#FDFDFD] truncate">{admin.username}</div>
              </div>
            )}
            <Button variant="ghost" size="icon" onClick={onLogout} title={t("shell.signOut")}>
              <LogOut className="h-4 w-4" strokeWidth={1.75} />
            </Button>
          </div>
        </div>
      </motion.aside>

      <AnimatePresence>
        {mobileMenuOpen && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="fixed inset-0 z-40 md:hidden bg-[#161616]/80 backdrop-blur-sm"
            onClick={() => setMobileMenuOpen(false)}
          >
            <motion.aside
              initial={{ x: dir === "rtl" ? "100%" : "-100%" }}
              animate={{ x: 0 }}
              exit={{ x: dir === "rtl" ? "100%" : "-100%" }}
              transition={{ duration: 0.24, ease: [0.32, 0.72, 0, 1] }}
              onClick={(e) => e.stopPropagation()}
              className="w-64 h-full bg-[#161616] border-e border-[#6E6E6E]/30 flex flex-col"
            >
              <div className="h-14 px-4 flex items-center justify-between border-b border-[#6E6E6E]/25">
                <span className="text-sm font-semibold">Didvan</span>
                <Button variant="ghost" size="icon" onClick={() => setMobileMenuOpen(false)}>
                  <X className="h-4 w-4" />
                </Button>
              </div>
              {renderNavList(true)}
            </motion.aside>
          </motion.div>
        )}
      </AnimatePresence>

      <div className="flex-1 flex flex-col min-w-0 h-full overflow-y-auto">
        <header className="h-14 border-b border-[#6E6E6E]/25 bg-[#1D1D1D] px-4 sm:px-6 flex items-center justify-between gap-3 sticky top-0 z-20">
          <div className="flex items-center gap-2.5">
            <Button
              variant="ghost"
              size="icon"
              className="md:hidden"
              onClick={() => setMobileMenuOpen(true)}
              aria-label="Open navigation"
            >
              <Menu className="h-4 w-4" />
            </Button>
            <motion.button
              type="button"
              whileTap={{ scale: 0.97 }}
              transition={SPRING_TACTILE}
              onClick={onOpenCommand}
              className="flex items-center gap-2 rounded-lg border-0 bg-[#242424] px-3 py-1.5 text-xs text-[#FDFDFD]/80 hover:text-[#FDFDFD] hover:bg-[#2C2C2C] transition-[background-color,color] duration-150 cursor-pointer"
            >
              <CommandIcon className="h-3.5 w-3.5 text-[#007BB5]" strokeWidth={1.75} />
              <span className="hidden sm:inline">{t("shell.command")}</span>
              <kbd className="ms-1 rounded bg-[#161616] px-1.5 py-0.5 text-[10px] font-mono text-[#FDFDFD]/80">
                ⌘K
              </kbd>
            </motion.button>
          </div>

          <div className="flex items-center gap-2.5">
            <Badge tone={wsConnected ? "blue" : "orange"}>
              <span
                className={cn(
                  "h-1.5 w-1.5 rounded-full",
                  wsConnected ? "bg-[#FDFDFD] animate-pulse" : "bg-[#1D1D1D]",
                )}
              />
              {wsConnected ? t("status.connected") : t("status.reconnecting")}
            </Badge>

            <div className="flex items-center gap-1.5">
              <Globe className="h-3.5 w-3.5 text-[#6E6E6E] shrink-0" strokeWidth={1.75} />
              <AppSelect
                value={locale}
                onValueChange={(v) => setLocale(v as Locale)}
                className="h-8 w-28 border-0 bg-[#242424] text-xs px-2.5"
                options={[
                  { value: "en", label: "EN" },
                  { value: "fa", label: "FA (RTL)" },
                  { value: "ru", label: "RU" },
                  { value: "zh", label: "ZH" },
                ]}
              />
            </div>
          </div>
        </header>

        <main className="flex-1 p-4 sm:p-6 w-full overflow-x-hidden">
          {children}
        </main>
      </div>
    </div>
  );
}
