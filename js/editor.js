
// CONFIGURAÇÕES

const API = "http://127.0.0.1:3000";

const token = sessionStorage.getItem(
    "curriculoflow_token"
);

const parametros = new URLSearchParams(
    window.location.search
);

let curriculoId = parametros.get("id");

let corSelecionada = "#2563eb";

let editorPronto = false;


// CAMPOS DO FORMULÁRIO

const campos = {
    nome: "Seu nome",
    cargo: "Cargo desejado",
    email: "",
    telefone: "",
    cidade: "",
    resumo: "Seu resumo profissional aparecerá aqui.",
    experiencia: "Suas experiências aparecerão aqui.",
    formacao: "Sua formação aparecerá aqui.",
    habilidades: "Suas habilidades aparecerão aqui.",
    idiomas: "Seus idiomas aparecerão aqui."
};


// ELEMENTOS

const botaoSalvar =
    document.getElementById("salvarCurriculo");

const statusSalvar =
    document.getElementById("statusSalvar");

const botaoPDF =
    document.getElementById("baixarPDF");

const botaoIA =
    document.getElementById("melhorarIA");

const statusIA =
    document.getElementById("statusIA");

const botoesCor =
    document.querySelectorAll(".cor");


// AUTENTICAÇÃO

function voltarLogin() {

    sessionStorage.removeItem(
        "curriculoflow_token"
    );

    window.location.replace("login.html");

}

async function requisicaoAutenticada(
    rota,
    opcoes = {}
) {

    const resposta = await fetch(
        `${API}${rota}`,
        {
            ...opcoes,

            headers: {
                ...opcoes.headers,

                "Authorization": `Bearer ${token}`
            }
        }
    );

    if (resposta.status === 401) {

        voltarLogin();

        throw new Error("Sessão expirada.");

    }

    if (!resposta.ok) {

        const erro = await resposta.text();

        throw new Error(
            erro || "Erro no servidor."
        );

    }

    return resposta;

}


// ATUALIZAR CURRÍCULO EM TEMPO REAL

Object.keys(campos).forEach(campo => {

    const input =
        document.getElementById(campo);

    const preview =
        document.getElementById(`cv-${campo}`);

    input.addEventListener("input", () => {

        preview.textContent =
            input.value.trim() || campos[campo];

    });

});


// ALTERAR A COR DO CURRÍCULO

function aplicarCor(cor) {

    const coresPermitidas = [
        "#2563eb",
        "#166534",
        "#111827",
        "#7e22ce",
        "#991b1b"
    ];

    if (!coresPermitidas.includes(cor)) {
        cor = "#2563eb";
    }

    corSelecionada = cor;

    document.documentElement.style.setProperty(
        "--cor-curriculo",
        cor
    );

    botoesCor.forEach(botao => {

        botao.classList.toggle(
            "selecionada",
            botao.dataset.cor === cor
        );

    });

}

botoesCor.forEach(botao => {

    botao.addEventListener("click", () => {

        aplicarCor(botao.dataset.cor);

    });

});


// EXPORTAR CURRÍCULO EM PDF

botaoPDF.addEventListener("click", () => {

    const nome = document
        .getElementById("nome")
        .value.trim();

    if (!nome) {

        alert(
            "Preencha seu nome antes de baixar o currículo."
        );

        document.getElementById("nome").focus();

        return;

    }

    const tituloOriginal = document.title;

    document.title = `Curriculo - ${nome}`;

    const secoesOcultas = [];

    document.querySelectorAll(".secao-cv")
        .forEach(secao => {

            const campo = secao.querySelector("p")
                .id.replace("cv-", "");

            const valor = document
                .getElementById(campo)
                .value.trim();

            if (!valor) {

                secao.style.display = "none";

                secoesOcultas.push(secao);

            }

        });

    const cargo =
        document.getElementById("cv-cargo");

    const ocultarCargo = !document
        .getElementById("cargo")
        .value.trim();

    if (ocultarCargo) {
        cargo.style.display = "none";
    }

    try {

        window.print();

    } finally {

        secoesOcultas.forEach(secao => {
            secao.style.display = "";
        });

        cargo.style.display = "";

        document.title = tituloOriginal;

    }

});


// INTELIGÊNCIA ARTIFICIAL

botaoIA.addEventListener("click", async () => {

    if (!editorPronto) {
        return;
    }

    const campoResumo =
        document.getElementById("resumo");

    const texto = campoResumo.value.trim();

    const cargo = document
        .getElementById("cargo")
        .value.trim();

    if (!texto || !cargo) {

        statusIA.textContent =
            "Preencha o cargo desejado e o resumo profissional.";

        return;

    }

    botaoIA.disabled = true;

    botaoIA.textContent = "Processando...";

    statusIA.textContent =
        "Enviando informações ao servidor.";

    try {

        const resposta =
            await requisicaoAutenticada(
                "/api/resumo",
                {
                    method: "POST",

                    headers: {
                        "Content-Type": "application/json"
                    },

                    body: JSON.stringify({
                        texto,
                        cargo
                    })
                }
            );

        const dados = await resposta.json();

        campoResumo.value = dados.resumo;

        campoResumo.dispatchEvent(
            new Event("input")
        );

        statusIA.textContent =
            "Resumo aprimorado com inteligência artificial!";

    } catch (erro) {

        statusIA.textContent = erro.message;

    } finally {

        botaoIA.disabled = false;

        botaoIA.textContent =
            "✦ Melhorar com IA";

    }

});


// COLETAR DADOS DO CURRÍCULO

function coletarDados() {

    const dados = {};

    Object.keys(campos).forEach(campo => {

        dados[campo] = document
            .getElementById(campo)
            .value.trim();

    });

    dados.cor = corSelecionada;

    return dados;

}


// SALVAR OU ATUALIZAR CURRÍCULO

async function salvarCurriculo() {

    if (!editorPronto) {
        return;
    }

    const dados = coletarDados();

    let titulo = document
        .getElementById("tituloCurriculo")
        .value.trim();

    if (!dados.nome) {

        statusSalvar.textContent =
            "Preencha seu nome completo.";

        statusSalvar.className = "status-erro";

        document.getElementById("nome").focus();

        return;

    }

    if (!titulo) {

        titulo = dados.cargo
            ? `Currículo - ${dados.cargo}`
            : `Currículo - ${dados.nome}`;

        titulo = Array.from(titulo)
            .slice(0, 150)
            .join("");

        document.getElementById(
            "tituloCurriculo"
        ).value = titulo;

    }

    botaoSalvar.disabled = true;

    botaoSalvar.textContent = "Salvando...";

    statusSalvar.textContent = "";
    statusSalvar.className = "";

    try {

        const rota = curriculoId
            ? `/api/curriculos/${curriculoId}`
            : "/api/curriculos";

        const metodo = curriculoId
            ? "PUT"
            : "POST";

        const resposta =
            await requisicaoAutenticada(
                rota,
                {
                    method: metodo,

                    headers: {
                        "Content-Type": "application/json"
                    },

                    body: JSON.stringify({
                        titulo,
                        dados
                    })
                }
            );

        const resultado = await resposta.json();

        curriculoId = String(resultado.id);

        const novaURL = new URL(
            window.location.href
        );

        novaURL.searchParams.set(
            "id",
            curriculoId
        );

        window.history.replaceState(
            {},
            "",
            novaURL
        );

        statusSalvar.textContent =
            "Currículo salvo com sucesso!";

        statusSalvar.className =
            "status-sucesso";

    } catch (erro) {

        statusSalvar.textContent = erro.message;

        statusSalvar.className = "status-erro";

    } finally {

        botaoSalvar.disabled = false;

        botaoSalvar.textContent =
            "Salvar currículo";

    }

}

botaoSalvar.addEventListener(
    "click",
    salvarCurriculo
);


// CARREGAR CURRÍCULO EXISTENTE

async function carregarCurriculo() {

    const resposta =
        await requisicaoAutenticada(
            `/api/curriculos/${curriculoId}`
        );

    const curriculo = await resposta.json();

    document.getElementById(
        "tituloCurriculo"
    ).value = curriculo.titulo;

    Object.keys(campos).forEach(campo => {

        const input =
            document.getElementById(campo);

        input.value =
            curriculo.dados[campo] || "";

        input.dispatchEvent(
            new Event("input")
        );

    });

    aplicarCor(
        curriculo.dados.cor || "#2563eb"
    );

    statusSalvar.textContent =
        "Currículo carregado com sucesso.";

    statusSalvar.className = "status-sucesso";

}


// INICIALIZAR EDITOR

async function inicializarEditor() {

    botaoSalvar.disabled = true;
    botaoIA.disabled = true;

    if (!token) {

        voltarLogin();

        return;

    }

    try {

        await requisicaoAutenticada("/api/me");

        aplicarCor("#2563eb");

        if (curriculoId !== null) {

            if (!/^[1-9]\d*$/.test(curriculoId)) {
                throw new Error("ID de currículo inválido.");
            }

            await carregarCurriculo();

        }

        editorPronto = true;

        botaoSalvar.disabled = false;
        botaoIA.disabled = false;

    } catch (erro) {

        statusSalvar.textContent =
            erro.message;

        statusSalvar.className =
            "status-erro";

    }

}

inicializarEditor();
