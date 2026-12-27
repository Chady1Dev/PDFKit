<script lang="ts">
  import type { PdfFormField } from "../../pdf";
  import { fieldValue, getFieldBox, isCheckboxChecked, isRadioChecked, type FormValues } from "../../editor/formFields";

  export let fields: PdfFormField[];
  export let scale: number;
  export let values: FormValues;
  export let onChange: (name: string, value: string) => void;
  export let onPrint: () => void;
</script>

<div class="absolute inset-0 pointer-events-none z-10">
  {#each fields as field}
    {@const box = getFieldBox(field, scale)}
    {#if field.type === "checkbox"}
      <button
        type="button"
        class="group absolute pointer-events-auto cursor-pointer rounded-[2px] transition-colors flex items-center justify-center p-0 select-none {isCheckboxChecked(field, values) ? 'bg-indigo-600 border border-indigo-700 text-white shadow-2xs' : 'bg-[#dbe5fc]/90 hover:bg-[#c3d5fa] dark:bg-indigo-950/60 dark:hover:bg-indigo-900/70 border border-[#7ca3f8] dark:border-indigo-400/50'}"
        style="left: {box.left}px; top: {box.top}px; width: {box.width}px; height: {box.height}px;"
        title={field.name}
        disabled={field.readOnly}
        on:click={() => onChange(field.name, isCheckboxChecked(field, values) ? "Off" : field.buttonValue || "On")}
      >
        <span class="absolute -inset-1.5 cursor-pointer" aria-hidden="true"></span>
        {#if isCheckboxChecked(field, values)}
          <svg viewBox="0 0 10 10" class="w-full h-full fill-none stroke-current stroke-[2.2] pointer-events-none" style="padding: 10%;">
            <polyline points="1.5 5 4 7.5 8.5 2" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
        {/if}
      </button>
    {:else if field.type === "radio"}
      <button
        type="button"
        class="group absolute pointer-events-auto cursor-pointer rounded-full transition-colors flex items-center justify-center p-0 select-none {isRadioChecked(field, values) ? 'bg-white border-2 border-indigo-600 shadow-2xs' : 'bg-[#dbe5fc]/90 hover:bg-[#c3d5fa] dark:bg-indigo-950/60 dark:hover:bg-indigo-900/70 border border-[#7ca3f8] dark:border-indigo-400/50'}"
        style="left: {box.left}px; top: {box.top}px; width: {box.width}px; height: {box.height}px;"
        title="{field.name} ({field.buttonValue || ''})"
        disabled={field.readOnly}
        on:click={() => onChange(field.name, field.buttonValue || "On")}
      >
        <span class="absolute -inset-1.5 cursor-pointer" aria-hidden="true"></span>
        {#if isRadioChecked(field, values)}
          <span class="rounded-full bg-indigo-600 pointer-events-none" style="width: 55%; height: 55%;"></span>
        {/if}
      </button>
    {:else if field.type === "choice" && field.options && field.options.length > 0}
      <select
        class="absolute pointer-events-auto rounded-[2px] bg-[#dbe5fc]/90 hover:bg-white focus:bg-white px-1 text-zinc-900 dark:bg-zinc-800 dark:hover:bg-zinc-700 dark:focus:bg-zinc-900 dark:text-zinc-100 border border-[#7ca3f8]/60 dark:border-indigo-400/50 focus:border-indigo-600 focus:outline-none shadow-none transition-colors cursor-pointer"
        style="left: {box.left}px; top: {box.top}px; width: {box.width}px; height: {box.height}px; font-size: {Math.max(7, Math.min(14, Math.round(box.height * 0.65)))}px; line-height: {box.height}px;"
        value={fieldValue(field, values)}
        disabled={field.readOnly}
        title={field.name}
        on:change={(e) => onChange(field.name, e.currentTarget.value)}
      >
        <option value="">--</option>
        {#each field.options as opt}
          <option value={opt}>{opt}</option>
        {/each}
      </select>
    {:else if field.type === "multiline"}
      <textarea
        class="absolute pointer-events-auto rounded-[2px] bg-[#dbe5fc]/90 hover:bg-[#d0deff] focus:bg-white dark:bg-indigo-950/40 dark:hover:bg-indigo-900/50 dark:focus:bg-zinc-900 dark:text-zinc-100 text-zinc-900 border border-[#7ca3f8]/50 dark:border-indigo-400/40 focus:border-indigo-600 focus:outline-none focus:ring-1 focus:ring-indigo-500/40 shadow-none transition-colors resize-none leading-snug"
        style="left: {box.left}px; top: {box.top}px; width: {box.width}px; height: {box.height}px; font-size: {Math.max(6, Math.min(18, Math.round(box.height * 0.5)))}px; padding: 2px 3px;"
        value={fieldValue(field, values)}
        disabled={field.readOnly}
        title={field.name}
        on:input={(e) => onChange(field.name, e.currentTarget.value)}
      ></textarea>
    {:else if field.type === "pushbutton"}
      <button
        type="button"
        class="absolute pointer-events-auto rounded-[2px] cursor-pointer bg-blue-500/0 hover:bg-blue-500/15 active:bg-blue-500/25 border border-transparent hover:border-blue-400/50 transition-colors"
        style="left: {box.left}px; top: {box.top}px; width: {box.width}px; height: {box.height}px;"
        title={field.name}
        on:click={() => {
          if (field.name.toLowerCase().includes("print")) {
            onPrint();
          }
        }}
      ></button>
    {:else}
      <input
        type="text"
        class="absolute pointer-events-auto rounded-[2px] bg-[#dbe5fc]/90 hover:bg-[#d0deff] focus:bg-white dark:bg-indigo-950/40 dark:hover:bg-indigo-900/50 dark:focus:bg-zinc-900 dark:text-zinc-100 text-zinc-900 border border-[#7ca3f8]/50 dark:border-indigo-400/40 focus:border-indigo-600 focus:outline-none focus:ring-1 focus:ring-indigo-500/40 shadow-none transition-colors"
        style="left: {box.left}px; top: {box.top}px; width: {box.width}px; height: {box.height}px; font-size: {Math.max(6, Math.min(20, Math.round(box.height * 0.65)))}px; line-height: {box.height}px; padding: 0 3px;"
        value={fieldValue(field, values)}
        disabled={field.readOnly}
        title={field.name}
        on:input={(e) => onChange(field.name, e.currentTarget.value)}
      />
    {/if}
  {/each}
</div>
