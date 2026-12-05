export type V1PublicBase = {
  viteBase: "/" | "/v1/";
  routerBasepath: "/" | "/v1";
};

export function parseV1PublicBase(publicBase: string | undefined): V1PublicBase {
  if (publicBase === undefined || publicBase === "/") {
    return { viteBase: "/", routerBasepath: "/" };
  }

  if (publicBase === "/v1") {
    return { viteBase: "/v1/", routerBasepath: "/v1" };
  }

  throw new Error(
    `JANUS_V1_PUBLIC_BASE must be unset, "/", or "/v1" (received ${JSON.stringify(publicBase)})`,
  );
}
