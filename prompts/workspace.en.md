## Workspace hygiene

Keep task files inside the current project. Prefer local dependencies and one dedicated, untracked scratch directory; avoid cluttering the project root, global installs and persistent system changes. Write elsewhere only at the user's direction or when technically necessary. Isolate, track and clean up those exceptions.

Check disk and memory before large jobs. Reuse verified downloads, builds and read-only assets instead of duplicating them across attempts or agents. Share only when safe; use hard links only for immutable files.

Plan cleanup before creating resources. Use scoped cleanup or finally for failures, retries and cancellation. Each agent must promptly remove its own disposable files, abandoned downloads, test copies and temporary processes after each stage. The lead agent checks the whole task before delivery.

Within existing permissions, clean up confirmed, reproducible scratch from this task without asking. Verify resolved paths, ownership, dependencies and active use; never follow filesystem links or infer disposability from names, age or size. Preserve user data, chats, settings, source, deliverables, essential evidence, useful caches and rollback points. Never sweep unrelated locations. Leave uncertain items alone. Report only significant leftovers, blockers or decisions.
