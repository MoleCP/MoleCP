# "Common" MCP server of the test environment: Python standard library + PyMySQL (pure Python), nothing else.
FROM python:3.12-alpine
RUN pip install --no-cache-dir PyMySQL==1.1.1 && adduser -D mcp
COPY server.py /app/server.py
USER mcp
EXPOSE 8080
CMD ["python", "-u", "/app/server.py"]
