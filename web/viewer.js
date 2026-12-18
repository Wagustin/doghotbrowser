const status = document.querySelector("#status");
const connection = document.querySelector("#connection");
const tokenInput = document.querySelector("#token");
const frame = document.querySelector("#desktop");

tokenInput.value = sessionStorage.getItem("human-token") || "";

document.querySelector("#control").addEventListener("click", async () => {
  const token = tokenInput.value.trim();
  if (!token) {
    status.textContent = "Introduce el token humano";
    tokenInput.focus();
    return;
  }
  sessionStorage.setItem("human-token", token);
  const response = await fetch("/control", {
    method: "POST",
    headers: { Authorization: `Bearer ${token}` },
  });
  if (response.status === 401) {
    status.textContent = "Token incorrecto (401)";
    return;
  }
  if (!response.ok) {
    status.textContent = `No se pudo tomar el control (${response.status})`;
    return;
  }
  status.textContent = "Control humano activo";
  connection.textContent = "Conectado";
  const url = new URL(frame.src);
  url.searchParams.set("autoconnect", "true");
  url.searchParams.set("view_only", "false");
  frame.src = url;
});

async function refreshStatus() {
  try {
    const response = await fetch("/status", { cache: "no-store" });
    if (!response.ok) return;
    const data = await response.json();
    status.textContent = data.human_in_control ? "Humano en control" : data.state || "Activo";
    document.querySelector("#rest").textContent = data.rest || "Activo";
    connection.textContent = "Conectado";
    if (data.proposals) {
      const list = document.querySelector("#proposals");
      list.replaceChildren(...data.proposals.map((item) => {
        const row = document.createElement("li");
        row.textContent = item.title || item.id;
        return row;
      }));
      if (!data.proposals.length) list.textContent = "Sin propuestas pendientes";
    }
  } catch {
    connection.textContent = "Desconectado";
  }
}

refreshStatus();
window.setInterval(refreshStatus, 1000);
