import { useNavigate } from "@solidjs/router";

export default function Index() {
  const navigate = useNavigate();
  navigate("/photos", { replace: true });
  return null;
}
