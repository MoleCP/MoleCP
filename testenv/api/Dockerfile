# REST test API for API modules (ADR 0060): Python standard library only.
FROM python:3.12-alpine
RUN adduser -D api
COPY server.py /app/server.py
USER api
EXPOSE 8080
CMD ["python", "-u", "/app/server.py"]
