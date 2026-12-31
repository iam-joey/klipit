import { useNavigate } from "react-router-dom";
import { forgetUploads } from "../bridge/cloudUpload";
import { resetAnalytics } from "./analytics";
import { useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useSession } from "./session";

/** Sign out. A request that fails leaves the person signed in and says so: the cookie would still work. */
export function useSignOut() {
  const { api } = useServices();
  const { end } = useSession();
  const navigate = useNavigate();
  return useSubmit(async () => {
    await api.signout();
    forgetUploads();
    resetAnalytics();
    end();
    navigate(paths.signin, { replace: true });
  });
}
