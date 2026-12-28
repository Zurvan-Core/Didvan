import { useCoreActions } from "@/components/core-actions";
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import {
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
  RouterProvider,
  useRouterState,
} from "@tanstack/react-router";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { type ComponentType, lazy, Suspense, useEffect, useState } from "react";
import { Toaster, toast } from "sonner";
import { AppShell } from "@/components/app-shell";
import { useTelemetry } from "@/hooks/useTelemetry";
import { api, getBasePath, setCsrfToken, stripBasePath } from "@/lib/api";
import { I18nProvider, useI18n } from "@/lib/i18n";
import { PAGE_VARIANTS } from "@/lib/motion";
import { AuthPage } from "@/pages/AuthPage";

const CHUNK_RELOAD_KEY = "didvan_chunk_reload_at";

function triggerGuardedReload(): boolean {
  try {
    const last = Number(window.sessionStorage.getItem(CHUNK_RELOAD_KEY) ?? "0");
    if (Date.now() - last > 10_000) {
      window.sessionStorage.setItem(CHUNK_RELOAD_KEY, String(Date.now()));
      window.location.reload();
      return true;
    }
  } catch {
    window.location.reload();
    return true;
  }
  return false;
}

if (typeof window !== "undefined") {
  window.addEventListener("vite:preloadError", (event) => {
    event.preventDefault();
    triggerGuardedReload();
  });
}

function lazyWithReload<T extends ComponentType<any>>(
  factory: () => Promise<{ default: T }>,
) {
  return lazy<T>(async () => {
    try {
      const mod = await factory();
      try {
        window.sessionStorage.removeItem(CHUNK_RELOAD_KEY);
      } catch {
      }
      return mod;
    } catch (err) {
      if (triggerGuardedReload()) {
        return new Promise<{ default: T }>(() => {});
      }
      throw err;
    }
  });
}

const OverviewPage = lazyWithReload(() =>
  import("@/pages/OverviewPage").then((m) => ({ default: m.OverviewPage })),
);
const CommandPalette = lazyWithReload(() =>
  import("@/components/command-palette").then((m) => ({ default: m.CommandPalette })),
);
const InboundsPage = lazyWithReload(() =>
  import("@/pages/InboundsPage").then((m) => ({ default: m.InboundsPage })),
);
const OutboundsPage = lazyWithReload(() =>
  import("@/pages/OutboundsPage").then((m) => ({ default: m.OutboundsPage })),
);
const RoutingPage = lazyWithReload(() =>
  import("@/pages/RoutingPage").then((m) => ({ default: m.RoutingPage })),
);
const ConfigIdePage = lazyWithReload(() =>
  import("@/pages/ConfigIdePage").then((m) => ({ default: m.ConfigIdePage })),
);
const UsersPage = lazyWithReload(() =>
  import("@/pages/UsersPage").then((m) => ({ default: m.UsersPage })),
);
const WorkersPage = lazyWithReload(() =>
  import("@/pages/WorkersPage").then((m) => ({ default: m.WorkersPage })),
);
const HostsPage = lazyWithReload(() => import("@/pages/HostsPage").then((m) => ({ default: m.HostsPage })));
const TunnelsPage = lazyWithReload(() => import("@/pages/TunnelsPage").then((m) => ({ default: m.TunnelsPage })));
const NodesPage = lazyWithReload(() =>
  import("@/pages/NodesPage").then((m) => ({ default: m.NodesPage })),
);
const RatesPage = lazyWithReload(() => import("@/pages/RatesPage").then(m=>({default:m.RatesPage})));
const SubscriptionsPage = lazyWithReload(() => import("@/pages/SubscriptionsPage").then(m=>({default:m.SubscriptionsPage})));
const OperationsPage = lazyWithReload(() =>
  import("@/pages/OperationsPage").then((m) => ({ default: m.OperationsPage })),
);
const SystemPage = lazyWithReload(() =>
  import("@/pages/SystemPage").then((m) => ({ default: m.SystemPage })),
);
const PanelSettingsPage = lazyWithReload(() =>
  import("@/pages/PanelSettingsPage").then((m) => ({ default: m.PanelSettingsPage })),
);
const ApiKeysPage = lazyWithReload(() =>
  import("@/pages/ApiKeysPage").then((m) => ({ default: m.ApiKeysPage })),
);
const ApiDocsPage = lazyWithReload(() =>
  import("@/pages/ApiDocsPage").then((m) => ({ default: m.ApiDocsPage })),
);
const PublicPortalPage = lazyWithReload(() =>
  import("@/pages/PublicPortalPage").then((m) => ({ default: m.PublicPortalPage })),
);
const SecurityPage = lazyWithReload(() =>
  import("@/pages/SecurityPage").then((m) => ({ default: m.SecurityPage })),
);
const GroupsPage = lazyWithReload(() =>
  import("@/pages/GroupsPage").then((m) => ({ default: m.GroupsPage })),
);
const QualityControlPage = lazyWithReload(() =>
  import("@/pages/QualityControlPage").then((m) => ({ default: m.QualityControlPage })),
);
const ZurvanPage = lazyWithReload(() =>
  import("@/pages/ZurvanPage").then((m) => ({ default: m.ZurvanPage })),
);

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: 1,
      refetchOnWindowFocus: false,
    },
  },
});

function PageSkeleton() {
  return (
    <div className="space-y-4">
      <div className="h-7 w-56 rounded-lg bg-[#242424] animate-pulse" />
      <div className="h-44 w-full rounded-xl bg-[#242424] animate-pulse" />
    </div>
  );
}

function RootLayout() {
  const rawPathname = useRouterState({ select: (s) => s.location.pathname });
  const pathname = stripBasePath(rawPathname);

  if (rawPathname.startsWith("/sub/") || rawPathname.startsWith("/portal/")) {
    const prefix = rawPathname.startsWith("/sub/") ? "/sub/" : "/portal/";
    const token = decodeURIComponent(rawPathname.slice(prefix.length).split("/")[0] ?? "");
    return (
      <Suspense fallback={<PageSkeleton />}>
        <PublicPortalPage token={token} />
      </Suspense>
    );
  }

  if (pathname.startsWith("/portal/")) {
    const token = decodeURIComponent(pathname.slice("/portal/".length).split("/")[0] ?? "");
    return (
      <Suspense fallback={<PageSkeleton />}>
        <PublicPortalPage token={token} />
      </Suspense>
    );
  }

  return <AuthenticatedLayout pathname={pathname} />;
}

function AuthenticatedLayout({ pathname }: { pathname: string }) {
  const { t } = useI18n();
  const [cmdOpen, setCmdOpen] = useState(false);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCmdOpen((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const { data: authStatus, isLoading, refetch } = useQuery({
    queryKey: ["auth-status"],
    queryFn: api.authStatus,
  });

  useEffect(() => {
    if (authStatus?.csrf_token) {
      setCsrfToken(authStatus.csrf_token);
    }
  }, [authStatus?.csrf_token]);

  const authenticated = Boolean(authStatus?.authenticated && authStatus.admin);
  const { data: myPerms } = useQuery({
    queryKey: ["auth-permissions"],
    queryFn: api.myPermissions,
    enabled: authenticated,
  });
  const telemetry = useTelemetry(authenticated);
  const core = useCoreActions(authenticated, pathname === "/");

  if (isLoading || !authStatus) {
    return (
      <div className="min-h-[100dvh] bg-[#1D1D1D] flex items-center justify-center p-6">
        <div className="w-full max-w-sm space-y-3">
          <div className="h-4 w-32 rounded bg-[#242424] animate-pulse" />
          <div className="h-24 w-full rounded-xl bg-[#242424] animate-pulse" />
        </div>
      </div>
    );
  }

  if (!authenticated || !authStatus.admin) {
    return (
      <AuthPage
        initialized={authStatus.initialized}
        version={authStatus.version}
        onAuthenticated={() => {
          void refetch();
        }}
      />
    );
  }

  const navigateTo = (to: string) => {
    void router.navigate({ to });
  };

  const handleLogout = async () => {
    try {
      await api.logout();
      setCsrfToken(null);
      toast.info(t("Signed out"));
      void refetch();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Logout failed"));
    }
  };

  const hasPerm = (section: string) =>
    authStatus.admin?.role === "super_admin" ||
    myPerms?.permissions?.[section] === "read" ||
    myPerms?.permissions?.[section] === "write";

  const renderPage = () => {
    if (pathname === "/inbounds") return <InboundsPage />;
    if (pathname === "/groups") return <GroupsPage />;
    if (pathname === "/outbounds") return <OutboundsPage />;
    if (pathname === "/routing") return <RoutingPage />;
    if (pathname === "/config") return <ConfigIdePage />;
    if (pathname === "/traffic-rates") return <RatesPage />;
    if (pathname === "/subscriptions") return <SubscriptionsPage />;
    if (pathname === "/users") return <UsersPage />;
    if (pathname === "/nodes") return <NodesPage />;
    if (pathname === "/tunnels" && authStatus.admin?.role === "super_admin") return <TunnelsPage />;
    if (pathname === "/hosts" && hasPerm("hosts")) return <HostsPage />;
    if (pathname === "/workers" && authStatus.admin?.role === "super_admin") return <WorkersPage />;
    if (pathname === "/operations") return <OperationsPage />;
    if (pathname === "/system") return <SystemPage />;
    if (pathname === "/settings") return <PanelSettingsPage />;
    if (pathname === "/api-keys") return <ApiKeysPage />;
    if (pathname === "/api-docs") return <ApiDocsPage />;
    if (pathname === "/quality-control" && authStatus.admin?.role === "super_admin") return <QualityControlPage />;
    if (pathname === "/zurvan") return <ZurvanPage />;
    if (pathname === "/security") {
      return (
        <SecurityPage
          currentAdmin={authStatus.admin!}
          onAdminUpdated={() => {
            void refetch();
          }}
        />
      );
    }
    return (
      <OverviewPage
        core={core}
        latestHost={telemetry.latestHost}
        hostHistory={telemetry.hostHistory}
        zurvanMetrics={telemetry.zurvanMetrics}
        onNavigate={navigateTo}
      />
    );
  };

  return (
    <>
      <AppShell
        currentPath={pathname}
        admin={authStatus.admin}
        permissions={myPerms?.permissions}
        wsConnected={telemetry.connected}
        onNavigate={navigateTo}
        onOpenCommand={() => setCmdOpen(true)}
        onLogout={handleLogout}
      >
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={pathname}
            variants={PAGE_VARIANTS}
            initial="initial"
            animate="animate"
            exit="exit"
          >
            <Suspense fallback={<PageSkeleton />}>{renderPage()}</Suspense>
          </motion.div>
        </AnimatePresence>
        <Outlet />
      </AppShell>

      {cmdOpen && (
        <Suspense fallback={null}>
          <CommandPalette admin={authStatus.admin}
            open={cmdOpen}
            onOpenChange={setCmdOpen}
            onNavigate={navigateTo}
            onRunKeygen={() => {
              navigateTo("/zurvan");
              toast.info(t("Opened Zurvan Credential Workshop"));
            }}
            onRestartCore={() => core.request("restart")}
          />
        </Suspense>
      )}
      {core.dialog}
    </>
  );
}

const rootRoute = createRootRoute({ component: RootLayout });
const indexRoute = createRoute({ getParentRoute: () => rootRoute, path: "/", component: () => null });
const inboundsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/inbounds", component: () => null });
const groupsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/groups", component: () => null });
const outboundsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/outbounds", component: () => null });
const routingRoute = createRoute({ getParentRoute: () => rootRoute, path: "/routing", component: () => null });
const configRoute = createRoute({ getParentRoute: () => rootRoute, path: "/config", component: () => null });
const ratesRoute = createRoute({ getParentRoute: () => rootRoute, path: "/traffic-rates", component: () => null });
const subscriptionsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/subscriptions", component: () => null });
const usersRoute = createRoute({ getParentRoute: () => rootRoute, path: "/users", component: () => null });
const nodesRoute = createRoute({ getParentRoute: () => rootRoute, path: "/nodes", component: () => null });
const tunnelsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/tunnels", component: () => null });
const hostsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/hosts", component: () => null });
const workersRoute = createRoute({ getParentRoute: () => rootRoute, path: "/workers", component: () => null });
const operationsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/operations", component: () => null });
const systemRoute = createRoute({ getParentRoute: () => rootRoute, path: "/system", component: () => null });
const settingsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/settings", component: () => null });
const apiKeysRoute = createRoute({ getParentRoute: () => rootRoute, path: "/api-keys", component: () => null });
const apiDocsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/api-docs", component: () => null });
const portalRoute = createRoute({ getParentRoute: () => rootRoute, path: "/portal/$token", component: () => null });
const subRoute = createRoute({ getParentRoute: () => rootRoute, path: "/sub/$token", component: () => null });
const qualityControlRoute = createRoute({ getParentRoute: () => rootRoute, path: "/quality-control", component: () => null });
const zurvanRoute = createRoute({ getParentRoute: () => rootRoute, path: "/zurvan", component: () => null });
const securityRoute = createRoute({ getParentRoute: () => rootRoute, path: "/security", component: () => null });

const routeTree = rootRoute.addChildren([
  indexRoute,
  inboundsRoute,
  groupsRoute,
  outboundsRoute,
  routingRoute,
  configRoute,
  ratesRoute,
  subscriptionsRoute,
  usersRoute,
  nodesRoute,
  tunnelsRoute,
  hostsRoute,
  workersRoute,
  operationsRoute,
  systemRoute,
  settingsRoute,
  apiKeysRoute,
  apiDocsRoute,
  portalRoute,
  subRoute,
  qualityControlRoute,
  zurvanRoute,
  securityRoute,
]);
function RouterErrorFallback({ error }: { error: unknown }) {
  const message = error instanceof Error ? error.message : "Unexpected page error";
  return (
    <div className="min-h-[60dvh] flex items-center justify-center p-6 bg-[#1D1D1D] text-[#FDFDFD]">
      <div className="w-full max-w-md rounded-xl bg-[#242424] p-5 space-y-4">
        <div className="text-sm font-semibold text-[#F08700]">Page Load Interrupted</div>
        <p className="text-xs font-mono text-[#FDFDFD]/80 break-all">{message}</p>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => window.location.reload()}
            className="rounded-lg bg-[#007BB5] hover:bg-[#00699B] px-3.5 py-2 text-xs font-medium text-[#FDFDFD] cursor-pointer"
          >
            Reload Page
          </button>
        </div>
      </div>
    </div>
  );
}

const isPublicSub =
  typeof window !== "undefined" &&
  (Boolean((window as Window & { __DIDVAN_PUBLIC_SUB__?: boolean }).__DIDVAN_PUBLIC_SUB__) ||
    window.location.pathname.startsWith("/sub/") ||
    window.location.pathname.startsWith("/portal/"));

const router = createRouter({
  routeTree,
  basepath: isPublicSub ? "/" : getBasePath() || "/",
  defaultErrorComponent: RouterErrorFallback,
});

function ThemedToaster() {
  const { dir } = useI18n();
  const isRtl = dir === "rtl";

  return (
    <Toaster
      dir={dir}
      theme="dark"
      position={isRtl ? "bottom-left" : "bottom-right"}
      closeButton
      toastOptions={{
        style: {
          border: "none",
          boxShadow: "0 10px 30px rgba(0, 0, 0, 0.45)",
          fontFamily: "var(--font-sans)",
          paddingInlineEnd: "2.25rem",
        },
        classNames: {
          toast: "!border-0 !bg-[#007BB5] !text-[#FDFDFD]",
          title: "!text-current !font-medium !text-start",
          description: "!text-current !opacity-90 !text-start",
          success: "!border-0 !bg-[#007BB5] !text-[#FDFDFD]",
          info: "!border-0 !bg-[#007BB5] !text-[#FDFDFD]",
          warning: "!border-0 !bg-[#F08700] !text-[#1D1D1D]",
          error: "!border-0 !bg-[#F08700] !text-[#1D1D1D]",
          closeButton: isRtl
            ? "!border-0 !bg-transparent !text-current hover:!bg-black/15 !right-auto !left-2 !top-2 !transform-none"
            : "!border-0 !bg-transparent !text-current hover:!bg-black/15 !left-auto !right-2 !top-2 !transform-none",
        },
      }}
    />
  );
}

export function App() {
  return (
    <MotionConfig reducedMotion="user">
      <I18nProvider>
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
          <ThemedToaster />
        </QueryClientProvider>
      </I18nProvider>
    </MotionConfig>
  );
}
