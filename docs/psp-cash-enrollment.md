# Habilitação de Pix Saque e Pix Troco

O `.env` representa provisoriamente a habilitação do merchant associado a
`PSP_BINDING_ID`. Essas informações não são configurações universais do PSP.
As URLs e credenciais de `.env.example` são exemplos, não uma descoberta automática
da configuração do Pix Simulator.

| Categoria interna | `modalidadeAgente` | Saque | Troco |
| --- | --- | --- | --- |
| `commercial_establishment` | `AGTEC` | Sim | Sim |
| `correspondent` | `AGTOT` | Sim | Sim |
| `other_legal_entity` | `AGTOT` | Sim | Não |
| `facilitator` | `AGFSS` | Sim | Não |

`other_legal_entity` representa a categoria específica de pessoa jurídica com
atividade principal ou secundária de serviços auxiliares a serviços financeiros
ou afins. Não significa qualquer pessoa jurídica. O código antigo `AGPSS` não é
usado em novas requisições.

`MERCHANT_CASH_FACILITATOR_ISPB` identifica o FSS e é serializado como
`prestadorDoServicoDeSaque`. A validação local verifica o formato de oito
caracteres `[0-9A-Z]`; a existência da instituição e sua habilitação dependem do
onboarding. As duas variáveis `MERCHANT_CASH_*` devem estar presentes juntas;
sem ambas, compras continuam disponíveis e operações de saque/troco são rejeitadas
antes da autenticação. Configuração parcial ou inválida é rejeitada em `from_env`.

No futuro, o módulo Merchant fornecerá a habilitação validada, produtos ativos,
categoria, FSS e vínculo com a conta recebedora. O PSP resolverá esses dados pelo
vínculo e continuará responsável por autenticar e construir as chamadas. O guia
consultado prevê um FSS por agente, sendo a mesma instituição do PSP recebedor,
com exceção específica para instituições cooperativas. Essas regras de vínculo
serão validadas no onboarding; não são comprovadas pelas variáveis de ambiente.

`PspService::create_charge` deriva um txid estável do UUID da cobrança, valida os
dados locais, autentica usando o cache existente, faz `PUT /cob/{txid}` e devolve
`IssuedCharge`. Não faz retentativa de emissão. A ligação com `ChargeService`, a
persistência do retorno e a classificação dos erros para a máquina de estados
continuam sendo etapas seguintes.

Referências:

- [API Pix oficial](https://github.com/bacen/pix-api/blob/master/openapi.yaml)
- [Guia de implementação do Pix Saque e Pix Troco, seções 2.1 e 2.2](https://www.bcb.gov.br/content/estabilidadefinanceira/pix/Guia_Implementacao_Pix_Saque_Troco.pdf)
