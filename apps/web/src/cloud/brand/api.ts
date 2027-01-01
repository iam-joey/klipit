// The brand kit and the saved templates (apps/api/src/brand.ts and templates.ts), over the Cloud website's client: the same session, the same errors.
// A logo's file goes straight to storage by a link the API signs; what comes back is held to its shape.

import type { TemplateStyle } from "@editdoc/index.ts";
import { CloudError, webAddress, type ApiRequest } from "../../bridge/cloudApi";

export const LOGO_TYPES = ["image/png", "image/jpeg", "image/webp"];
export const MOST_LOGO_BYTES = 2 * 1024 * 1024;
export const MOST_COLOURS = 4;

export interface BrandKit {
  colours: string[];
  font: string | null;
  /** The fonts there are to choose from. */
  fonts: string[];
  logo: { url: string; width: number; height: number } | null;
}

export interface SavedTemplate {
  id: string;
  name: string;
  style: TemplateStyle;
  /** Put on the clips of new videos. At most one is. */
  isDefault: boolean;
}

export interface Templates {
  templates: SavedTemplate[];
  limit: number;
}

export interface BrandApi {
  kit(): Promise<BrandKit>;
  save(change: { colours?: string[]; font?: string | null }): Promise<BrandKit>;
  setLogo(file: File): Promise<BrandKit>;
  removeLogo(): Promise<BrandKit>;
  templates(): Promise<Templates>;
  createTemplate(template: { name: string; style: TemplateStyle; isDefault?: boolean }): Promise<Templates>;
  updateTemplate(id: string, change: { name?: string; style?: TemplateStyle; isDefault?: boolean }): Promise<Templates>;
  deleteTemplate(id: string): Promise<Templates>;
}

type Body = Record<string, unknown>;
const isBody = (value: unknown): value is Body => typeof value === "object" && value !== null && !Array.isArray(value);
const list = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);
const unknownAnswer = () => new CloudError(502, "server_error", "Clipkit answered in a way this page does not know.", "Reload the page and try again.");

function readKit(body: Body): BrandKit {
  if (!Array.isArray(body.colours) || !Array.isArray(body.fonts)) throw unknownAnswer();
  const texts = (value: unknown[]) => value.filter((v): v is string => typeof v === "string");
  const logo = isBody(body.logo) && webAddress(body.logo.url) ? { url: String(body.logo.url), width: Number(body.logo.width), height: Number(body.logo.height) } : null;
  return { colours: texts(body.colours).filter((colour) => /^#[0-9a-fA-F]{6}$/.test(colour)), font: typeof body.font === "string" ? body.font : null, fonts: texts(body.fonts), logo };
}

async function readTemplates(body: Body): Promise<Templates> {
  if (!Array.isArray(body.templates) || typeof body.limit !== "number") throw unknownAnswer();
  // The check of a style is the edit document's, which the first page has no use for: fetched with the first answer that holds templates.
  const { parseStyle } = await import("@editdoc/index.ts");
  const templates = list(body.templates)
    .filter(isBody)
    .flatMap((template) => {
      const style = parseStyle(template.style);
      return style.ok && typeof template.id === "string" && typeof template.name === "string"
        ? [{ id: template.id, name: template.name, style: style.style, isDefault: template.isDefault === true }]
        : [];
    });
  return { templates, limit: body.limit };
}

export function createHttpBrand(request: ApiRequest, send: typeof fetch = (...sent) => fetch(...sent)): BrandApi {
  const kit = async (method: string, path: string, body?: unknown) => readKit(await request(method, path, body));
  const templates = async (method: string, path: string, body?: unknown) => readTemplates(await request(method, path, body));
  const one = (id: string) => `/api/templates/${encodeURIComponent(id)}`;
  return {
    kit: () => kit("GET", "/api/brand"),
    save: (change) => kit("PATCH", "/api/brand", change),
    async setLogo(file) {
      const link = await request("POST", "/api/brand/logo", { type: file.type, size: file.size });
      if (!webAddress(link.url) || !isBody(link.headers)) throw unknownAnswer();
      let sent: Response;
      try {
        // To storage, not to the API: no cookie goes with it.
        sent = await send(String(link.url), { method: "PUT", headers: link.headers as Record<string, string>, body: file, credentials: "omit" });
      } catch {
        throw new CloudError(0, "offline", "The picture could not be sent.", "Check your internet connection, then try again.");
      }
      if (!sent.ok) throw new CloudError(sent.status, "upload_incomplete", "The picture could not be sent.", "Try again.");
      return kit("POST", "/api/brand/logo/complete");
    },
    removeLogo: () => kit("DELETE", "/api/brand/logo"),
    templates: () => templates("GET", "/api/templates"),
    createTemplate: (template) => templates("POST", "/api/templates", template),
    updateTemplate: (id, change) => templates("PATCH", one(id), change),
    deleteTemplate: (id) => templates("DELETE", one(id)),
  };
}
