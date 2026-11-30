import { Avatar, AvatarFallback, AvatarImage } from "@gremlet/ui/components/avatar";
import { UserRound } from "lucide-react";

export function AgentAvatar({ name, imageUrl }: { name: string; imageUrl?: string }) {
  return (
    <Avatar role="img" aria-label={name}>
      {imageUrl && <AvatarImage src={imageUrl} alt="" />}
      <AvatarFallback className="bg-agent-avatar text-accent-foreground">
        <UserRound className="size-4" aria-hidden />
      </AvatarFallback>
    </Avatar>
  );
}
