// @vitest-environment jsdom

import { StrictMode } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Provider } from "@/app/Provider";
import { Toaster } from "@/app/Toaster";
import { loadPwaRegistration } from "@/components/PwaRegistration";
import { PwaUpdatePrompt } from "@/components/PwaUpdatePrompt";

vi.mock("@/components/PwaRegistration", () => ({
  loadPwaRegistration: vi.fn(),
}));

const mockedLoadPwaRegistration = vi.mocked(loadPwaRegistration);
type PwaRegistrationModule = Awaited<ReturnType<typeof loadPwaRegistration>>;
type RegisterSW = PwaRegistrationModule["registerSW"];

function createPwaRegistrationModule(registerSW: RegisterSW): PwaRegistrationModule {
  return {
    default: {} as PwaRegistrationModule,
    registerSW,
  } as PwaRegistrationModule;
}

function createServiceWorkerRegistration(
  overrides: Partial<ServiceWorkerRegistration>,
): ServiceWorkerRegistration {
  return {
    update: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  } as unknown as ServiceWorkerRegistration;
}

function renderPrompt() {
  render(PwaPromptTestHarness());
}

function PwaPromptTestHarness() {
  return (
    <Provider>
      <PwaUpdatePrompt />
      <Toaster />
    </Provider>
  );
}

describe("PwaUpdatePrompt", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    window.matchMedia =
      window.matchMedia ||
      ((query: string) =>
        ({
          matches: false,
          media: query,
          onchange: null,
          addEventListener: vi.fn(),
          removeEventListener: vi.fn(),
          addListener: vi.fn(),
          removeListener: vi.fn(),
          dispatchEvent: vi.fn(),
        }) as MediaQueryList);
  });

  afterEach(() => {
    cleanup();
  });

  it("checks for a startup update and prompts when a waiting worker already exists", async () => {
    const updateServiceWorker = vi.fn().mockResolvedValue(undefined);
    const registration = createServiceWorkerRegistration({
      waiting: {} as ServiceWorker,
      update: vi.fn().mockResolvedValue(undefined),
    });

    mockedLoadPwaRegistration.mockResolvedValue(
      createPwaRegistrationModule(
        vi.fn((options) => {
          queueMicrotask(() => {
            options?.onRegisteredSW?.("/sw.js", registration);
          });

          return updateServiceWorker;
        }) as RegisterSW,
      ),
    );

    renderPrompt();

    await waitFor(() => {
      expect(registration.update).toHaveBeenCalledTimes(1);
    });

    await screen.findByText("Update available");

    fireEvent.click(screen.getByRole("button", { name: "Update" }));

    await waitFor(() => {
      expect(updateServiceWorker).toHaveBeenCalledWith(true);
    });
  });

  it("keeps the update action available if activating the waiting worker fails", async () => {
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
    const updateServiceWorker = vi.fn().mockRejectedValue(new Error("activation failed"));
    const registration = createServiceWorkerRegistration({
      waiting: {} as ServiceWorker,
      update: vi.fn().mockResolvedValue(undefined),
    });

    mockedLoadPwaRegistration.mockResolvedValue(
      createPwaRegistrationModule(
        vi.fn((options) => {
          queueMicrotask(() => {
            options?.onRegisteredSW?.("/sw.js", registration);
          });

          return updateServiceWorker;
        }) as RegisterSW,
      ),
    );

    renderPrompt();

    const updateButton = await screen.findByRole("button", { name: "Update" });

    fireEvent.click(updateButton);

    await waitFor(() => {
      expect(updateServiceWorker).toHaveBeenCalledWith(true);
    });

    await waitFor(() => {
      expect(consoleError).toHaveBeenCalledWith("PWA update activation failed:", expect.any(Error));
    });

    expect(screen.getByRole("button", { name: "Update" })).toBeDefined();

    consoleError.mockRestore();
  });

  it("shows a single update prompt when a new version becomes waiting during startup", async () => {
    const updateServiceWorker = vi.fn().mockResolvedValue(undefined);
    const registration = createServiceWorkerRegistration({
      update: vi.fn().mockResolvedValue(undefined),
    });

    let registerOptions: Parameters<RegisterSW>[0] | undefined;

    mockedLoadPwaRegistration.mockResolvedValue(
      createPwaRegistrationModule(
        vi.fn((options) => {
          registerOptions = options;

          queueMicrotask(() => {
            options?.onRegisteredSW?.("/sw.js", registration);
          });

          return updateServiceWorker;
        }) as RegisterSW,
      ),
    );

    renderPrompt();

    await waitFor(() => {
      expect(registration.update).toHaveBeenCalledTimes(1);
    });

    registerOptions?.onNeedRefresh?.();
    registerOptions?.onNeedRefresh?.();

    await screen.findByText("Update available");

    await waitFor(() => {
      expect(screen.getAllByRole("button", { name: "Update" })).toHaveLength(1);
    });
  });

  it("keeps the update prompt non-dismissible", async () => {
    const registration = createServiceWorkerRegistration({
      waiting: {} as ServiceWorker,
      update: vi.fn().mockResolvedValue(undefined),
    });

    mockedLoadPwaRegistration.mockResolvedValue(
      createPwaRegistrationModule(
        vi.fn((options) => {
          queueMicrotask(() => {
            options?.onRegisteredSW?.("/sw.js", registration);
          });

          return vi.fn().mockResolvedValue(undefined);
        }) as RegisterSW,
      ),
    );

    renderPrompt();

    const title = await screen.findByText("Update available");
    const toastElement = title.closest('[data-scope="toast"]');

    expect(toastElement).not.toBeNull();
    expect(toastElement?.querySelector("button[aria-label='Close']")).toBeNull();
  });

  it("keeps update-check failures silent for users", async () => {
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
    const registration = createServiceWorkerRegistration({
      update: vi.fn().mockRejectedValue(new Error("update failed")),
    });

    mockedLoadPwaRegistration.mockResolvedValue(
      createPwaRegistrationModule(
        vi.fn((options) => {
          queueMicrotask(() => {
            options?.onRegisteredSW?.("/sw.js", registration);
          });

          return vi.fn().mockResolvedValue(undefined);
        }) as RegisterSW,
      ),
    );

    renderPrompt();

    await waitFor(() => {
      expect(registration.update).toHaveBeenCalledTimes(1);
    });

    await waitFor(() => {
      expect(consoleError).toHaveBeenCalledWith(
        "PWA startup update check failed:",
        expect.any(Error),
      );
    });

    expect(screen.queryByText("Update available")).toBeNull();

    consoleError.mockRestore();
  });

  it("keeps registration setup failures silent for users", async () => {
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});

    mockedLoadPwaRegistration.mockRejectedValue(new Error("registration failed"));

    renderPrompt();

    await waitFor(() => {
      expect(consoleError).toHaveBeenCalledWith(
        "PWA registration bootstrap failed:",
        expect.any(Error),
      );
    });

    expect(screen.queryByText("Update available")).toBeNull();

    consoleError.mockRestore();
  });

  it("ignores async registration resolution after unmount", async () => {
    let resolveRegistration: ((value: PwaRegistrationModule) => void) | undefined;
    const registerSW = vi.fn(() => vi.fn().mockResolvedValue(undefined)) as RegisterSW;

    mockedLoadPwaRegistration.mockReturnValue(
      new Promise<PwaRegistrationModule>((resolve) => {
        resolveRegistration = resolve;
      }),
    );

    const { unmount } = render(PwaPromptTestHarness());
    unmount();

    resolveRegistration?.(createPwaRegistrationModule(registerSW));
    await Promise.resolve();
    await Promise.resolve();

    expect(registerSW).not.toHaveBeenCalled();
    expect(screen.queryByText("Update available")).toBeNull();
  });

  it("shows the update prompt cleanly under React StrictMode", async () => {
    const updateServiceWorker = vi.fn().mockResolvedValue(undefined);
    const registration = createServiceWorkerRegistration({
      waiting: {} as ServiceWorker,
      update: vi.fn().mockResolvedValue(undefined),
    });
    const registerSW = vi.fn((options) => {
      options?.onRegisteredSW?.("/sw.js", registration);
      return updateServiceWorker;
    }) as RegisterSW;

    mockedLoadPwaRegistration.mockResolvedValue(createPwaRegistrationModule(registerSW));

    render(
      <StrictMode>
        <PwaPromptTestHarness />
      </StrictMode>,
    );

    await screen.findByText("Update available");
    expect(registerSW).toHaveBeenCalledTimes(1);
    expect(screen.getAllByRole("button", { name: "Update" })).toHaveLength(1);
  });
});
