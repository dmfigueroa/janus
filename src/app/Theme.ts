import { createSystem, defaultConfig, defineConfig } from "@chakra-ui/react";
import { dialogAnatomy, toastAnatomy } from "@chakra-ui/react/anatomy";

const janusConfig = defineConfig({
  preflight: true,
  conditions: {
    hover: [
      "@media (hover: hover) and (pointer: fine)",
      "&:is(:hover, [data-hover]):not(:disabled, [data-disabled])",
    ],
  },
  globalCss: {
    ".chakra-dialog__content": {
      maxHeight:
        "calc(100dvh - 2rem - env(safe-area-inset-top, 0px) - env(safe-area-inset-bottom, 0px))",
      display: "flex",
      flexDirection: "column",
      "& > form": { display: "flex", flexDirection: "column", minHeight: 0 },
      "& .chakra-dialog__body": { overflowY: "auto", overscrollBehavior: "contain", minHeight: 0 },
      "& .chakra-dialog__header, & .chakra-dialog__footer": { flexShrink: 0 },
      "& .chakra-dialog__footer": { flexDirection: { base: "column-reverse", sm: "row" } },
      "& button": { minHeight: "44px" },
      "& .chakra-dialog__footer button": { width: { base: "100%", sm: "auto" } },
      "& .chakra-dialog__close-trigger": { minWidth: "44px" },
      "& button:active:not(:disabled)": { transform: "scale(0.97)" },
    },
    html: {
      WebkitTapHighlightColor: "transparent",
      textSizeAdjust: "100%",
      overscrollBehavior: "none",
      scrollPaddingBottom: "calc(4rem + env(safe-area-inset-bottom, 0px))",
    },
    "html, body": {
      minHeight: "100%",
    },
    body: {
      overscrollBehavior: "none",
      background: "bg.canvas",
      color: "fg.default",
      fontFamily: "body",
      textRendering: "optimizeLegibility",
    },
    "a, button, [role='button'], summary": {
      touchAction: "manipulation",
    },
    "button, [role='button'], summary, nav a": {
      userSelect: "none",
      WebkitUserSelect: "none",
      WebkitTouchCallout: "none",
    },
    "input:not([type='checkbox'], [type='radio']), textarea, select": {
      "@media (pointer: coarse)": {
        fontSize: "1rem !important",
      },
    },
    "::selection": {
      background: "colorPalette.solid",
      color: "colorPalette.contrast",
    },
  },
  theme: {
    keyframes: {
      "dialog-enter": {
        from: { opacity: 0, transform: "scale(0.97)" },
        to: { opacity: 1, transform: "scale(1)" },
      },
      "dialog-exit": { from: { opacity: 1 }, to: { opacity: 0 } },
    },
    slotRecipes: {
      dialog: {
        slots: dialogAnatomy.keys(),
        variants: {
          motionPreset: {
            scale: {
              content: {
                _open: {
                  animationName: "dialog-enter",
                  animationDuration: "200ms",
                  animationTimingFunction: "cubic-bezier(0.23, 1, 0.32, 1)",
                  _motionReduce: { animationName: "none" },
                },
                _closed: {
                  animationName: "dialog-exit",
                  animationDuration: "140ms",
                  animationTimingFunction: "ease-out",
                  _motionReduce: { animationName: "none" },
                },
              },
            },
          },
        },
      },
      toast: {
        slots: toastAnatomy.keys(),
        base: {
          root: {
            width: "fit-content",
            alignItems: "center",
            gap: "4",
            "&[data-type=success]": { bg: "bg.surface", color: "fg.default" },
          },
          actionTrigger: {
            bg: "accent.solid",
            color: "accent.contrast",
            _hover: { bg: "pink.600" },
          },
        },
      },
    },
    tokens: {
      fonts: {
        body: {
          value:
            '"Inter", ui-sans-serif, system-ui, sans-serif, "Apple Color Emoji", "Segoe UI Emoji", "Segoe UI Symbol", "Noto Color Emoji"',
        },
        heading: {
          value:
            '"Inter", ui-sans-serif, system-ui, sans-serif, "Apple Color Emoji", "Segoe UI Emoji", "Segoe UI Symbol", "Noto Color Emoji"',
        },
      },
      fontSizes: {
        xs: { value: "0.75rem" },
        sm: { value: "0.875rem" },
        md: { value: "1rem" },
        lg: { value: "1.125rem" },
        "2xl": { value: "1.875rem" },
      },
      fontWeights: {
        medium: { value: 500 },
        bold: { value: 700 },
        extrabold: { value: 800 },
      },
      letterSpacings: {
        tight: { value: "-0.025em" },
        display: { value: "-0.05em" },
        wide: { value: "0.05em" },
      },
      radii: {
        sm: { value: "12px" },
        md: { value: "14px" },
        lg: { value: "16px" },
        card: { value: "18px" },
      },
      durations: {
        fast: { value: "150ms" },
        normal: { value: "200ms" },
        slow: { value: "300ms" },
      },
      easings: {
        out: { value: "ease-out" },
        standard: { value: "ease-in-out" },
      },
      shadows: {
        card: { value: "0 25px 50px -12px rgb(0 0 0 / 0.25)" },
        overlay: { value: "0 10px 15px -3px rgb(0 0 0 / 0.2)" },
        button: { value: "0 1px 2px 0 rgb(0 0 0 / 0.05)" },
      },
    },
    semanticTokens: {
      colors: {
        "bg.canvas": {
          value: { base: "#ffffff", _dark: "#141218" },
        },
        "bg.surface": {
          value: { base: "#ffffff", _dark: "#201d25" },
        },
        "bg.subtle": {
          value: { base: "#f5f5f4", _dark: "#28242e" },
        },
        "fg.default": {
          value: { base: "#1a1a1a", _dark: "#fafafa" },
        },
        "fg.muted": {
          value: { base: "#737373", _dark: "#a8a4af" },
        },
        "border.default": {
          value: { base: "#e5e5e5", _dark: "#28242e" },
        },
        "accent.solid": {
          value: "{colors.pink.500}",
        },
        "accent.contrast": {
          value: "#ffffff",
        },
        "status.error": {
          value: "#dc2626",
        },
        "gray.focusRing": {
          value: "{colors.pink.500}",
        },
      },
    },
  },
});

export const janusSystem = createSystem(defaultConfig, janusConfig);
