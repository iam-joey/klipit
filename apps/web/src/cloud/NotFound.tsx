import { Link } from "react-router-dom";
import { PageHeader } from "../ui";
import { paths } from "./paths";

export const NotFound = () => (
  <div className="page">
    <PageHeader title="Page not found">There is nothing at this address.</PageHeader>
    <Link to={paths.home}>Go to Home</Link>
  </div>
);
