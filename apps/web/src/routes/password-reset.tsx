import { createFileRoute } from "@tanstack/react-router";
import { PasswordResetPage } from "../password-reset/reset-page";

export const Route = createFileRoute("/password-reset")({ component: PasswordResetPage });
